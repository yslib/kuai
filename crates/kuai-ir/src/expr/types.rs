use super::Error;
use crate::expr_abi::{Opcode, PRIMITIVE_LAYOUTS, TypeCode, TypeLayout};
use std::collections::BTreeMap;

/// Allocation is driven by physical requirements, not by a closed list of dtypes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct StorageClass {
    pub words: u32,
    pub align_words: u32,
}

#[derive(Clone, Debug)]
pub struct TypeRegistry {
    layouts: BTreeMap<TypeCode, StorageClass>,
}

impl Default for TypeRegistry {
    fn default() -> Self {
        let layouts = PRIMITIVE_LAYOUTS
            .iter()
            .map(|layout| {
                (
                    layout.ty,
                    StorageClass {
                        words: layout.words,
                        align_words: layout.align_words,
                    },
                )
            })
            .collect();
        Self { layouts }
    }
}

impl TypeRegistry {
    /// Core codes 0..0x8000 are reserved for versioned ABI definitions.
    /// Experimental types use explicitly assigned codes, never insertion order.
    pub fn register(&mut self, ty: TypeCode, class: StorageClass) -> Result<(), Error> {
        if ty.0 < 0x8000 {
            return Err(Error::ReservedType(ty));
        }
        if class.words == 0
            || !class.align_words.is_power_of_two()
            || !class.words.is_multiple_of(class.align_words)
        {
            return Err(Error::InvalidLayout);
        }
        if self.layouts.contains_key(&ty) {
            return Err(Error::DuplicateType(ty));
        }
        self.layouts.insert(ty, class);
        Ok(())
    }

    pub fn layout(&self, ty: TypeCode) -> Result<StorageClass, Error> {
        self.layouts.get(&ty).copied().ok_or(Error::UnknownType(ty))
    }

    pub(crate) fn abi_layout(&self, ty: TypeCode) -> Result<TypeLayout, Error> {
        let class = self.layout(ty)?;
        Ok(TypeLayout {
            ty,
            reserved: 0,
            words: class.words,
            align_words: class.align_words,
        })
    }
}

/// Lossless means value representability, not mathematical exactness of an
/// operation, preservation of all NaN payloads, or a vendor execution guarantee.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conversion {
    Lossless,
    PotentiallyLossy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrecisionPolicy {
    #[default]
    FollowRules,
    RejectLossyImplicit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnaryRule {
    pub operand: TypeCode,
    pub result: TypeCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BinaryRule {
    pub lhs: TypeCode,
    pub rhs: TypeCode,
    pub result: TypeCode,
}

/// A new type can provide a different rule set without changing the IR or
/// allocator. All selected signatures must be implemented by the eventual
/// vendor; registering a storage layout alone does not provide arithmetic.
pub trait TypeRules {
    fn unary(&self, op: Opcode, input: TypeCode) -> Option<UnaryRule>;
    fn binary(&self, op: Opcode, lhs: TypeCode, rhs: TypeCode) -> Option<BinaryRule>;
    fn conversion(&self, from: TypeCode, to: TypeCode) -> Option<Conversion>;
}

/// First-pass type policy based on the existing KuTypeTraits/result-type
/// helpers. Numeric/null/overflow behavior of the future evaluator is a
/// separate contract; this is not yet a vendor-conformance claim.
#[derive(Clone, Copy, Debug, Default)]
pub struct PrimitiveRules;

// Promotion order is a language policy, not an ABI code ordering or a
// physical storage ordering. Adding a type layout does not change this policy.
const LEGACY_PROMOTION_ORDER: [TypeCode; 7] = [
    TypeCode::BOOL,
    TypeCode::I8,
    TypeCode::I16,
    TypeCode::I32,
    TypeCode::I64,
    TypeCode::F32,
    TypeCode::F64,
];

fn primitive_rank(ty: TypeCode) -> Option<usize> {
    LEGACY_PROMOTION_ORDER
        .iter()
        .position(|&candidate| candidate == ty)
}

fn integer_bits(ty: TypeCode) -> Option<u32> {
    match ty {
        TypeCode::I8 => Some(8),
        TypeCode::I16 => Some(16),
        TypeCode::I32 => Some(32),
        TypeCode::I64 => Some(64),
        _ => None,
    }
}

fn floating(ty: TypeCode) -> bool {
    matches!(ty, TypeCode::F32 | TypeCode::F64)
}

impl TypeRules for PrimitiveRules {
    fn unary(&self, op: Opcode, input: TypeCode) -> Option<UnaryRule> {
        primitive_rank(input)?;
        let ty = match op {
            Opcode::Negate | Opcode::Abs if input != TypeCode::BOOL => input,
            Opcode::Sin | Opcode::Cos | Opcode::Exp | Opcode::Sqrt | Opcode::Log => {
                if input == TypeCode::F32 {
                    TypeCode::F32
                } else {
                    TypeCode::F64
                }
            }
            _ => return None,
        };
        Some(UnaryRule {
            operand: ty,
            result: ty,
        })
    }

    fn binary(&self, op: Opcode, lhs: TypeCode, rhs: TypeCode) -> Option<BinaryRule> {
        let rank = primitive_rank(lhs)?.max(primitive_rank(rhs)?);
        let common = LEGACY_PROMOTION_ORDER[rank];
        let (compute, result) = match op {
            Opcode::Add | Opcode::Sub | Opcode::Mul => {
                // bool -> i8 -> i16 -> i32, as in ku_binary_result_type.
                let result = if rank < 3 {
                    LEGACY_PROMOTION_ORDER[rank + 1]
                } else {
                    common
                };
                (result, result)
            }
            Opcode::Div => (common, common),
            Opcode::Equal
            | Opcode::NotEqual
            | Opcode::Less
            | Opcode::LessEqual
            | Opcode::Greater
            | Opcode::GreaterEqual => (common, TypeCode::BOOL),
            _ => return None,
        };
        Some(BinaryRule {
            lhs: compute,
            rhs: compute,
            result,
        })
    }

    fn conversion(&self, from: TypeCode, to: TypeCode) -> Option<Conversion> {
        primitive_rank(from)?;
        primitive_rank(to)?;
        let lossless = from == to
            || from == TypeCode::BOOL
            || matches!((integer_bits(from), integer_bits(to)), (Some(a), Some(b)) if a <= b)
            || (from == TypeCode::F32 && to == TypeCode::F64)
            || (floating(to)
                && integer_bits(from)
                    .is_some_and(|bits| bits - 1 <= if to == TypeCode::F32 { 24 } else { 53 }));
        Some(if lossless {
            Conversion::Lossless
        } else {
            Conversion::PotentiallyLossy
        })
    }
}
