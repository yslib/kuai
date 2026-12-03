use super::{Conversion, Error, PrecisionPolicy, TypeRegistry, TypeRules};
use crate::expr_abi::{OpClass, Opcode, TypeCode};
use crate::storage::{Idx, IndexVec};

macro_rules! index_id {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub struct $name(u32);
        impl Idx for $name {
            fn new(index: usize) -> Self {
                Self(u32::try_from(index).expect("expression ID exceeds u32::MAX"))
            }
            fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}

index_id!(ValueId);
index_id!(ParameterId);
index_id!(TensorId);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tensor {
    pub element_type: TypeCode,
    pub rank: u32,
}

/// One SSA value per record, in dependency order. IDs belong to this program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub ty: TypeCode,
    pub op: Operation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    Parameter(ParameterId),
    /// Canonical raw words (64-bit values use low word followed by high word).
    Constant(Vec<u32>),
    Cast(ValueId),
    Unary {
        op: Opcode,
        input: ValueId,
    },
    Binary {
        op: Opcode,
        lhs: ValueId,
        rhs: ValueId,
    },
    Select {
        condition: ValueId,
        on_true: ValueId,
        on_false: ValueId,
    },
    TensorLoad {
        tensor: TensorId,
        indices: Vec<ValueId>,
    },
}

impl Operation {
    pub(crate) fn for_each_input(&self, mut f: impl FnMut(ValueId)) {
        match self {
            Self::Parameter(_) | Self::Constant(_) => {}
            Self::Cast(value) | Self::Unary { input: value, .. } => f(*value),
            Self::Binary { lhs, rhs, .. } => {
                f(*lhs);
                f(*rhs);
            }
            Self::Select {
                condition,
                on_true,
                on_false,
            } => {
                f(*condition);
                f(*on_true);
                f(*on_false);
            }
            Self::TensorLoad { indices, .. } => {
                indices.iter().copied().for_each(f);
            }
        }
    }
}

/// Produced only by Builder. This keeps dependency order and type rules checked.
#[derive(Clone, Debug)]
pub struct Program {
    pub(crate) types: TypeRegistry,
    pub(crate) values: IndexVec<ValueId, Node>,
    pub(crate) params: IndexVec<ParameterId, TypeCode>,
    pub(crate) tensors: IndexVec<TensorId, Tensor>,
    pub(crate) result: ValueId,
}

impl Program {
    pub fn values(&self) -> &IndexVec<ValueId, Node> {
        &self.values
    }
    pub fn parameters(&self) -> &IndexVec<ParameterId, TypeCode> {
        &self.params
    }
    pub fn tensors(&self) -> &IndexVec<TensorId, Tensor> {
        &self.tensors
    }
    pub fn types(&self) -> &TypeRegistry {
        &self.types
    }
    pub fn result(&self) -> ValueId {
        self.result
    }
}

pub struct Builder<'a> {
    types: TypeRegistry,
    rules: &'a dyn TypeRules,
    precision: PrecisionPolicy,
    values: IndexVec<ValueId, Node>,
    params: IndexVec<ParameterId, TypeCode>,
    tensors: IndexVec<TensorId, Tensor>,
}

impl<'a> Builder<'a> {
    pub fn new(types: TypeRegistry, rules: &'a dyn TypeRules, precision: PrecisionPolicy) -> Self {
        Self {
            types,
            rules,
            precision,
            values: IndexVec::new(),
            params: IndexVec::new(),
            tensors: IndexVec::new(),
        }
    }

    pub fn value_type(&self, id: ValueId) -> Result<TypeCode, Error> {
        self.values
            .get(id)
            .map(|node| node.ty)
            .ok_or(Error::BadValue(id))
    }

    fn emit(&mut self, ty: TypeCode, op: Operation) -> Result<ValueId, Error> {
        self.types.layout(ty)?;
        u32::try_from(self.values.len()).map_err(|_| Error::Limit)?;
        Ok(self.values.push(Node { ty, op }))
    }

    /// Parameters are supplied per evaluation by a kernel skeleton (e.g. index
    /// bindings, source values, or captured scalars), not by the expression VM.
    pub fn parameter(&mut self, ty: TypeCode) -> Result<ValueId, Error> {
        self.types.layout(ty)?;
        u32::try_from(self.params.len()).map_err(|_| Error::Limit)?;
        let id = self.params.push(ty);
        self.emit(ty, Operation::Parameter(id))
    }

    pub fn tensor(&mut self, element_type: TypeCode, rank: u32) -> Result<TensorId, Error> {
        self.types.layout(element_type)?;
        u32::try_from(self.tensors.len()).map_err(|_| Error::Limit)?;
        Ok(self.tensors.push(Tensor { element_type, rank }))
    }

    pub fn constant_bits(&mut self, ty: TypeCode, words: &[u32]) -> Result<ValueId, Error> {
        let expected = self.types.layout(ty)?.words;
        if words.len() != expected as usize {
            return Err(Error::WrongWordCount {
                expected,
                actual: words.len(),
            });
        }
        self.emit(ty, Operation::Constant(words.to_vec()))
    }

    pub fn constant_i64(&mut self, value: i64) -> Result<ValueId, Error> {
        let bits = value as u64;
        self.constant_bits(TypeCode::I64, &[bits as u32, (bits >> 32) as u32])
    }

    pub fn constant_f32(&mut self, value: f32) -> Result<ValueId, Error> {
        self.constant_bits(TypeCode::F32, &[value.to_bits()])
    }

    pub fn constant_f64(&mut self, value: f64) -> Result<ValueId, Error> {
        let bits = value.to_bits();
        self.constant_bits(TypeCode::F64, &[bits as u32, (bits >> 32) as u32])
    }

    fn check_cast(&self, from: TypeCode, to: TypeCode, implicit: bool) -> Result<(), Error> {
        self.types.layout(to)?;
        if from == to {
            return Ok(());
        }
        let conversion = self
            .rules
            .conversion(from, to)
            .ok_or(Error::UnsupportedConversion(from, to))?;
        if implicit
            && self.precision == PrecisionPolicy::RejectLossyImplicit
            && conversion == Conversion::PotentiallyLossy
        {
            return Err(Error::LossyImplicitConversion(from, to));
        }
        Ok(())
    }

    fn cast_checked(&mut self, value: ValueId, to: TypeCode) -> Result<ValueId, Error> {
        if self.value_type(value)? == to {
            Ok(value)
        } else {
            self.emit(to, Operation::Cast(value))
        }
    }

    pub fn cast(&mut self, value: ValueId, to: TypeCode) -> Result<ValueId, Error> {
        self.check_cast(self.value_type(value)?, to, false)?;
        self.cast_checked(value, to)
    }

    pub fn unary(&mut self, op: Opcode, input: ValueId) -> Result<ValueId, Error> {
        let ty = self.value_type(input)?;
        let rule = self
            .rules
            .unary(op, ty)
            .filter(|_| op.class() == OpClass::Unary)
            .ok_or(Error::UnsupportedOperation(op, ty, None))?;
        self.types.layout(rule.result)?;
        self.check_cast(ty, rule.operand, true)?;
        let input = self.cast_checked(input, rule.operand)?;
        self.emit(rule.result, Operation::Unary { op, input })
    }

    pub fn binary(&mut self, op: Opcode, lhs: ValueId, rhs: ValueId) -> Result<ValueId, Error> {
        let (left, right) = (self.value_type(lhs)?, self.value_type(rhs)?);
        let rule = self
            .rules
            .binary(op, left, right)
            .filter(|_| op.class() == OpClass::Binary)
            .ok_or(Error::UnsupportedOperation(op, left, Some(right)))?;
        self.types.layout(rule.result)?;
        // Validate both conversions before changing the program.
        self.check_cast(left, rule.lhs, true)?;
        self.check_cast(right, rule.rhs, true)?;
        let lhs = self.cast_checked(lhs, rule.lhs)?;
        let rhs = self.cast_checked(rhs, rule.rhs)?;
        self.emit(rule.result, Operation::Binary { op, lhs, rhs })
    }

    fn expect_type(&self, value: ValueId, expected: TypeCode) -> Result<(), Error> {
        let actual = self.value_type(value)?;
        if actual == expected {
            Ok(())
        } else {
            Err(Error::TypeMismatch { expected, actual })
        }
    }

    /// Eager select: both operands are already computed. Not lazy control flow.
    pub fn select(
        &mut self,
        condition: ValueId,
        on_true: ValueId,
        on_false: ValueId,
    ) -> Result<ValueId, Error> {
        self.expect_type(condition, TypeCode::BOOL)?;
        let ty = self.value_type(on_true)?;
        self.expect_type(on_false, ty)?;
        self.emit(
            ty,
            Operation::Select {
                condition,
                on_true,
                on_false,
            },
        )
    }

    pub fn load(&mut self, tensor: TensorId, indices: &[ValueId]) -> Result<ValueId, Error> {
        let binding = *self.tensors.get(tensor).ok_or(Error::BadTensor(tensor))?;
        if indices.len() != binding.rank as usize {
            return Err(Error::WrongRank {
                expected: binding.rank,
                actual: indices.len(),
            });
        }
        for &index in indices {
            self.expect_type(index, TypeCode::I64)?;
        }
        self.emit(
            binding.element_type,
            Operation::TensorLoad {
                tensor,
                indices: indices.to_vec(),
            },
        )
    }

    pub fn finish(self, result: ValueId) -> Result<Program, Error> {
        self.value_type(result)?;
        Ok(Program {
            types: self.types,
            values: self.values,
            params: self.params,
            tensors: self.tensors,
            result,
        })
    }
}
