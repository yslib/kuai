//! Device expression ABI v1. This module is the Rust source of truth for the
//! expression wire format, independent of the host VM and compiler IR.
//! All offsets refer to 32-bit words, not bytes. No Rust enum discriminant,
//! Vec, reference or bool crosses the ABI in these records.

use core::marker::PhantomData;

pub const ABI_VERSION: u32 = 1;

/// Open integer code, rather than a Rust enum with invalid discriminants.
/// Core primitive numbers intentionally match the current runtime primitive tags.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TypeCode(pub u16);

macro_rules! primitive_types {
    ($( $name:ident = $code:literal => ($words:literal, $align:literal) ),* $(,)?) => {
        impl TypeCode {
            pub const NONE: Self = Self(0);
            $(pub const $name: Self = Self($code);)*
        }
        pub const PRIMITIVE_LAYOUTS: &[TypeLayout] = &[
            $(TypeLayout { ty: TypeCode::$name, reserved: 0, words: $words, align_words: $align },)*
        ];
    };
}

primitive_types! {
    BOOL = 1 => (1, 1),
    I8 = 2 => (1, 1),
    I16 = 3 => (1, 1),
    I32 = 4 => (1, 1),
    I64 = 5 => (2, 2),
    F32 = 6 => (1, 1),
    F64 = 7 => (2, 2),
}

/// These are storage requirements, not a description of arithmetic semantics.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypeLayout {
    pub ty: TypeCode,
    pub reserved: u16,
    pub words: u32,
    pub align_words: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpClass {
    Parameter,
    Constant,
    Cast,
    TensorLoad,
    Select,
    Unary,
    Binary,
}

macro_rules! opcodes {
    ($( $name:ident = $code:literal => $class:ident ),* $(,)?) => {
        /// Validated Rust opcode. On the ABI use its raw u16 code.
        #[repr(u16)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Opcode { $($name = $code,)* }

        impl Opcode {
            pub const ALL: &'static [Self] = &[$(Self::$name,)*];
            pub const fn from_raw(raw: u16) -> Option<Self> {
                match raw { $($code => Some(Self::$name),)* _ => None }
            }
            pub const fn class(self) -> OpClass {
                match self { $(Self::$name => OpClass::$class,)* }
            }
            pub const fn name(self) -> &'static str {
                match self { $(Self::$name => stringify!($name),)* }
            }
        }
    };
}

// Numeric codes are explicit and append-only. The operation family plus the
// three type codes is the fully resolved instruction signature.
opcodes! {
    Parameter = 1 => Parameter,
    Constant = 2 => Constant,
    Cast = 3 => Cast,
    TensorLoad = 4 => TensorLoad,
    Select = 5 => Select,
    Negate = 16 => Unary,
    Abs = 17 => Unary,
    Sin = 18 => Unary,
    Cos = 19 => Unary,
    Exp = 20 => Unary,
    Sqrt = 21 => Unary,
    Log = 22 => Unary,
    Add = 32 => Binary,
    Sub = 33 => Binary,
    Mul = 34 => Binary,
    Div = 35 => Binary,
    Equal = 48 => Binary,
    NotEqual = 49 => Binary,
    Less = 50 => Binary,
    LessEqual = 51 => Binary,
    Greater = 52 => Binary,
    GreaterEqual = 53 => Binary,
}

/// Fixed 24-byte instruction. All input slots are read before the result is
/// written; dst may reuse a dead input's slot. Operand interpretation:
/// Parameter: a = parameter index; Constant: a = constant-word offset.
/// Cast/Unary: a = source slot. Binary: a,b = source slots.
/// Select: a = BOOL slot; b,c = result-typed slots (eager select).
/// TensorLoad: a = tensor binding index, b = index-table start, c = rank;
/// each entry in the index table is an I64 scratch slot offset.
/// Unused type fields are NONE; unused operands are zero.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instruction {
    pub opcode: u16,
    pub result_type: TypeCode,
    pub lhs_type: TypeCode,
    pub rhs_type: TypeCode,
    pub dst: u32,
    pub a: u32,
    pub b: u32,
    pub c: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TensorBinding {
    pub element_type: TypeCode,
    pub reserved: u16,
    pub rank: u32,
}

/// Scratch storage is per evaluation, aligned to scratch_align_words * 4 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgramHeader {
    pub abi_version: u32,
    pub scratch_words: u32,
    pub scratch_align_words: u32,
    pub result_word: u32,
    pub result_type: TypeCode,
    pub reserved: u16,
}

/// Borrowed host-memory view. The owner must remain alive while a foreign
/// consumer reads it. A vendor must copy/upload data before asynchronous use.
/// The pointed-to arrays are not device pointers and must not be freed by it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RawSlice<'a, T> {
    pub data: *const T,
    pub len: u32,
    borrow: PhantomData<&'a [T]>,
}

impl<'a, T> RawSlice<'a, T> {
    pub(crate) fn new(values: &'a [T]) -> Self {
        Self {
            data: if values.is_empty() {
                core::ptr::null()
            } else {
                values.as_ptr()
            },
            len: u32::try_from(values.len()).expect("validated ABI slice length"),
            borrow: PhantomData,
        }
    }
}

/// In-process C layout, not a portable serialized file format.
/// A future C header can emit a concrete slice struct for each element type.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ProgramView<'a> {
    pub header: ProgramHeader,
    pub instructions: RawSlice<'a, Instruction>,
    pub constants: RawSlice<'a, u32>,
    pub parameter_types: RawSlice<'a, TypeCode>,
    pub tensor_bindings: RawSlice<'a, TensorBinding>,
    pub index_words: RawSlice<'a, u32>,
    pub type_layouts: RawSlice<'a, TypeLayout>,
}
