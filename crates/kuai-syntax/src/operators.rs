//! Built-in Pratt operators. Each row declares a token's spelling and its roles
//! for values, dimension arithmetic and dimension comparisons.
//! Delimiters such as `=`, `|` and `..` belong to their enclosing grammar.
use crate::lexer::Token;

macro_rules! operator_table {
    ($emit:ident $(, $context:tt)?) => {
        $emit! {
            $($context)?
            KwIf        "if" { ternary Conditional(Conditional, Right); }
            Or          "||" { infix(LogicalOr, Left) value Or; }
            And         "&&" { infix(LogicalAnd, Left) value And; }
            Eq          "==" { infix(Equality, Left) value Equal compare Eq; }
            Ne          "!=" { infix(Equality, Left) value NotEqual compare Ne; }
            Lt          "<"  { infix(Comparison, Left) value Less compare Lt; }
            Le          "<=" { infix(Comparison, Left) value LessEqual compare Le; }
            Gt          ">"  { infix(Comparison, Left) value Greater compare Gt; }
            Ge          ">=" { infix(Comparison, Left) value GreaterEqual compare Ge; }
            Plus        "+"  { infix(Sum, Left) value Plus dim Add; }
            Minus       "-"  { prefix Negate(Prefix); infix(Sum, Left) value Minus dim Sub; }
            Star        "*"  { infix(Product, Left) value Star dim Mul; }
            Slash       "/"  { infix(Product, Left) value Slash dim Div; }
            Percent     "%"  { infix(Product, Left) value Percent dim Rem; }
            Bang        "!"  { prefix Not(Prefix); }
            Hash        "#"  { prefix ShapeOf(Prefix); }
            Power       "**" { infix(Power, Right) value Power; }
            Dot         "."  { postfix Member(Postfix); }
            DoubleColon "::" { postfix Qualified(Postfix); }
            LParen      "("  { postfix Call(Postfix); }
            LBracket    "["  { postfix Index(Postfix); }
        }
    };
}
pub(crate) use operator_table;

// Ordered from weakest to strongest. Zero starts an unrestricted expression.
#[repr(u8)]
#[derive(Clone, Copy)]
enum Precedence {
    Conditional = 1,
    LogicalOr,
    LogicalAnd,
    Equality,
    Comparison,
    Sum,
    Product,
    Prefix,
    Power,
    Postfix,
}

#[derive(Clone, Copy)]
enum Associativity {
    Left,
    Right,
}

impl Associativity {
    fn binding_powers(self, precedence: Precedence) -> (u8, u8) {
        let left = precedence as u8;
        // With an inclusive threshold, only a right-associative RHS can take a tie.
        let right = match self {
            Self::Left => left + 1,
            Self::Right => left,
        };
        (left, right)
    }
}

pub(crate) enum Prefix {
    Negate,
    Not,
    ShapeOf,
}

pub(crate) enum Tail {
    Binary { op: BinaryOp, right_bp: u8 },
    Conditional { right_bp: u8 },
    Call,
    Index,
    Member,
    Qualified,
}

macro_rules! define_operators {
    ($($token:ident $symbol:literal {
        $(prefix $prefix:ident($prefix_prec:ident);)?
        $(infix($prec:ident, $assoc:ident) $(value $binary:ident)? $(dim $dim:ident)? $(compare $cmp:ident)?;)?
        $(ternary $ternary:ident($ternary_prec:ident, $ternary_assoc:ident);)?
        $(postfix $postfix:ident($postfix_prec:ident);)?
    })*) => {
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub enum BinaryOp {
            $($( $( $binary, )? )?)*
        }

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum DimBinaryOp {
            $($( $( $dim, )? )?)*
        }

        impl BinaryOp {
            pub(crate) fn symbol(self) -> &'static str {
                match self {
                    $($( $( Self::$binary => $symbol, )? )?)*
                }
            }
        }

        impl DimBinaryOp {
            pub(crate) fn symbol(self) -> &'static str {
                match self {
                    $($( $( Self::$dim => $symbol, )? )?)*
                }
            }
        }

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum DimCompareOp {
            $($( $( $cmp, )? )?)*
        }

        impl DimCompareOp {
            pub(crate) fn symbol(self) -> &'static str {
                match self {
                    $($( $( Self::$cmp => $symbol, )? )?)*
                }
            }
        }

        pub(crate) fn dim_compare(token: Token) -> Option<DimCompareOp> {
            match token {
                $($( $( Token::$token => Some(DimCompareOp::$cmp), )? )?)*
                _ => None,
            }
        }

        pub(crate) fn dim_infix(token: &Token) -> Option<(u8, DimBinaryOp, u8)> {
            match token {
                $($( $(Token::$token => {
                    let (left, right) = Associativity::$assoc.binding_powers(Precedence::$prec);
                    Some((left, DimBinaryOp::$dim, right))
                },)? )?)*
                _ => None,
            }
        }

        pub(crate) fn prefix(token: &Token) -> Option<(Prefix, u8)> {
            match token {
                $($(Token::$token => Some((Prefix::$prefix, Precedence::$prefix_prec as u8)),)?)*
                _ => None,
            }
        }

        // A token can have both a prefix and a trailing role, but only one trailing role.
        #[deny(unreachable_patterns)]
        pub(crate) fn tail(token: &Token) -> Option<(u8, Tail)> {
            match token {
                $(
                    $($(Token::$token => {
                        let (left_bp, right_bp) =
                            Associativity::$assoc.binding_powers(Precedence::$prec);
                        Some((left_bp, Tail::Binary { op: BinaryOp::$binary, right_bp }))
                    },)?)?
                    $(Token::$token => {
                        let (left_bp, right_bp) =
                            Associativity::$ternary_assoc.binding_powers(Precedence::$ternary_prec);
                        Some((left_bp, Tail::$ternary { right_bp }))
                    },)?
                    $(Token::$token => Some((Precedence::$postfix_prec as u8, Tail::$postfix)),)?
                )*
                _ => None,
            }
        }
    };
}
operator_table!(define_operators);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_right_associative_rhs_accepts_equal_precedence() {
        let (left, right) = Associativity::Left.binding_powers(Precedence::Sum);
        assert!(left < right);
        let (left, right) = Associativity::Right.binding_powers(Precedence::Sum);
        assert_eq!(left, right);
    }
}
