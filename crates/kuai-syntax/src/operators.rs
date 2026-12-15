//! Built-in Pratt operators. Each row declares a token's spelling and its roles
//! before or after an expression. `dim` opts an infix operator into tensor
//! shapes. Delimiters such as `=`, `|` and `..` belong to their enclosing grammar.
use crate::lexer::Token;

macro_rules! operator_table {
    ($emit:ident $(, $context:tt)?) => {
        $emit! {
            $($context)?
            KwIf        "if" { ternary Conditional(Conditional, Right); }
            Eq          "==" { infix Equal(Equality, Left); }
            Ne          "!=" { infix NotEqual(Equality, Left); }
            Lt          "<"  { infix Less(Comparison, Left); }
            Le          "<=" { infix LessEqual(Comparison, Left); }
            Gt          ">"  { infix Greater(Comparison, Left); }
            Ge          ">=" { infix GreaterEqual(Comparison, Left); }
            Plus        "+"  { infix Plus(Sum, Left) dim Add; }
            Minus       "-"  { prefix Negate(Prefix); infix Minus(Sum, Left) dim Sub; }
            Star        "*"  { infix Star(Product, Left) dim Mul; }
            Slash       "/"  { infix Slash(Product, Left) dim Div; }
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
    Equality,
    Comparison,
    Sum,
    Product,
    Prefix,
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
        $(infix $binary:ident($prec:ident, $assoc:ident) $(dim $dim:ident)?;)?
        $(ternary $ternary:ident($ternary_prec:ident, $ternary_assoc:ident);)?
        $(postfix $postfix:ident($postfix_prec:ident);)?
    })*) => {
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub enum BinaryOp {
            $($( $binary, )?)*
        }

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum DimBinaryOp {
            $($( $( $dim, )? )?)*
        }

        impl BinaryOp {
            pub(crate) fn pretty_label(self) -> &'static str {
                match self {
                    $($( Self::$binary => concat!("<", $symbol, ">"), )?)*
                }
            }

            fn dimension(self) -> Option<DimBinaryOp> {
                match self {
                    $($( $( Self::$binary => Some(DimBinaryOp::$dim), )? )?)*
                    _ => None,
                }
            }
        }

        impl DimBinaryOp {
            pub(crate) fn binary(self) -> BinaryOp {
                match self {
                    $($( $( Self::$dim => BinaryOp::$binary, )? )?)*
                }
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
                    $(Token::$token => {
                        let (left_bp, right_bp) =
                            Associativity::$assoc.binding_powers(Precedence::$prec);
                        Some((left_bp, Tail::Binary { op: BinaryOp::$binary, right_bp }))
                    },)?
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

pub(crate) fn dim_infix(token: &Token) -> Option<(u8, DimBinaryOp, u8)> {
    let (left_bp, Tail::Binary { op, right_bp }) = tail(token)? else {
        return None;
    };
    Some((left_bp, op.dimension()?, right_bp))
}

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
