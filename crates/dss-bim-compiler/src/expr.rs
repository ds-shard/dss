//! The language of `[derived]` (RFC-0065 §3): whole numbers and fractions, comparisons, and five
//! pure functions. No floating point, so the same text gives the same number everywhere.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use thiserror::Error;

/// How deep an expression may nest: far past what anyone writes by hand, and short of the stack.
const MAX_DEPTH: u32 = 32;

/// Why an expression has no value.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ExprError {
    /// The text is not an expression.
    #[error("cannot read `{text}`: {why}")]
    Syntax {
        /// The expression.
        text: String,
        /// What is wrong with it.
        why: String,
    },
    /// A name nobody defines.
    #[error("`{0}` is neither a parameter nor derived")]
    UnknownName(String),
    /// A division by zero.
    #[error("division by zero")]
    DivisionByZero,
    /// A number past what the arithmetic holds.
    #[error("overflow")]
    Overflow,
    /// A function called with something it does not take.
    #[error("{0}")]
    Argument(String),
}

/// A fraction in lowest terms, its denominator above zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ratio {
    num: i64,
    den: i64,
}

impl Ratio {
    /// The whole number `n`.
    #[must_use]
    pub const fn whole(n: i64) -> Self {
        Self { num: n, den: 1 }
    }

    /// The whole number this is, if it is one.
    #[must_use]
    pub const fn as_whole(self) -> Option<i64> {
        if self.den == 1 { Some(self.num) } else { None }
    }

    fn new(num: i128, den: i128) -> Result<Self, ExprError> {
        if den == 0 {
            return Err(ExprError::DivisionByZero);
        }
        let (mut a, mut b) = (num.unsigned_abs(), den.unsigned_abs());
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let common = i128::try_from(a.max(1)).map_err(|_| ExprError::Overflow)?;
        let sign = den.signum();
        let fit = |n: i128| i64::try_from(n).map_err(|_| ExprError::Overflow);
        Ok(Self {
            num: fit(sign * num / common)?,
            den: fit(sign * den / common)?,
        })
    }

    fn parts(self) -> (i128, i128) {
        (self.num.into(), self.den.into())
    }

    fn add(self, other: Self) -> Result<Self, ExprError> {
        let ((a, b), (c, d)) = (self.parts(), other.parts());
        Self::new(a * d + c * b, b * d)
    }

    fn negate(self) -> Result<Self, ExprError> {
        let (a, b) = self.parts();
        Self::new(-a, b)
    }

    fn times(self, other: Self) -> Result<Self, ExprError> {
        let ((a, b), (c, d)) = (self.parts(), other.parts());
        Self::new(a * c, b * d)
    }

    fn over(self, other: Self) -> Result<Self, ExprError> {
        let ((a, b), (c, d)) = (self.parts(), other.parts());
        Self::new(a * d, b * c)
    }

    /// The multiple of `step` next below (or, with `up`, next above) this number.
    fn to_step(self, step: Self, up: bool) -> Result<Self, ExprError> {
        if step.num <= 0 {
            return Err(ExprError::Argument("a step must be above zero".into()));
        }
        let (num, den) = self.over(step)?.parts();
        let steps = if up {
            -(-num).div_euclid(den)
        } else {
            num.div_euclid(den)
        };
        Self::new(steps, 1)?.times(step)
    }
}

impl Ord for Ratio {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let ((a, b), (c, d)) = (self.parts(), other.parts());
        (a * d).cmp(&(c * b))
    }
}

impl PartialOrd for Ratio {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Ratio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, self.den)
        }
    }
}

/// What an expression comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Value {
    /// A number.
    Number(Ratio),
    /// The answer of a comparison.
    Truth(bool),
}

impl Value {
    fn number(self) -> Result<Ratio, ExprError> {
        match self {
            Self::Number(n) => Ok(n),
            Self::Truth(_) => Err(ExprError::Argument(
                "a comparison is no number to reckon with".into(),
            )),
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(n) => n.fmt(f),
            Self::Truth(it) => it.fmt(f),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Less,
    AtMost,
    More,
    AtLeast,
    Equal,
    Differs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Function {
    Min,
    Max,
    Clamp,
    FloorQ,
    CeilQ,
}

impl Function {
    fn named(name: &str) -> Option<(Self, usize)> {
        Some(match name {
            "min" => (Self::Min, 2),
            "max" => (Self::Max, 2),
            "clamp" => (Self::Clamp, 3),
            "floor_q" => (Self::FloorQ, 2),
            "ceil_q" => (Self::CeilQ, 2),
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    Number(i64),
    Name(String),
    Negate(Box<Node>),
    Pair(Op, Box<Node>, Box<Node>),
    Call(Function, Vec<Node>),
}

/// An expression, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expr(Node);

impl Expr {
    /// Reads `text`.
    ///
    /// # Errors
    /// It is no expression, or calls a function outside the five.
    pub fn parse(text: &str) -> Result<Self, ExprError> {
        let fail = |why: String| ExprError::Syntax {
            text: text.to_string(),
            why,
        };
        let tokens = tokens(text).map_err(fail)?;
        let mut reader = Reader {
            tokens: &tokens,
            at: 0,
            depth: 0,
        };
        let node = reader.comparison().map_err(fail)?;
        match reader.peek() {
            None => Ok(Self(node)),
            Some(rest) => Err(fail(format!("{rest:?} is left over"))),
        }
    }

    /// The names it refers to.
    #[must_use]
    pub fn names(&self) -> BTreeSet<&str> {
        let mut names = BTreeSet::new();
        let mut open = vec![&self.0];
        while let Some(node) = open.pop() {
            match node {
                Node::Number(_) => {}
                Node::Name(name) => {
                    names.insert(name.as_str());
                }
                Node::Negate(inner) => open.push(inner),
                Node::Pair(_, a, b) => open.extend([&**a, &**b]),
                Node::Call(_, args) => open.extend(args),
            }
        }
        names
    }

    /// What it comes to where names mean what `scope` says.
    ///
    /// # Errors
    /// An unknown name, a division by zero, an overflow, or a comparison where a number belongs.
    pub fn eval(&self, scope: &BTreeMap<String, Value>) -> Result<Value, ExprError> {
        eval(&self.0, scope)
    }
}

fn eval(node: &Node, scope: &BTreeMap<String, Value>) -> Result<Value, ExprError> {
    let number = |node| eval(node, scope)?.number();
    Ok(Value::Number(match node {
        Node::Number(n) => Ratio::whole(*n),
        Node::Name(name) => {
            let found = scope.get(name).copied();
            return found.ok_or_else(|| ExprError::UnknownName(name.clone()));
        }
        Node::Negate(inner) => number(inner)?.negate()?,
        Node::Pair(op, a, b) => {
            let (a, b) = (number(a)?, number(b)?);
            match op {
                Op::Add => a.add(b)?,
                Op::Sub => a.add(b.negate()?)?,
                Op::Mul => a.times(b)?,
                Op::Div => a.over(b)?,
                Op::Less => return Ok(Value::Truth(a < b)),
                Op::AtMost => return Ok(Value::Truth(a <= b)),
                Op::More => return Ok(Value::Truth(a > b)),
                Op::AtLeast => return Ok(Value::Truth(a >= b)),
                Op::Equal => return Ok(Value::Truth(a == b)),
                Op::Differs => return Ok(Value::Truth(a != b)),
            }
        }
        Node::Call(function, args) => {
            let args = args.iter().map(number).collect::<Result<Vec<_>, _>>()?;
            match (function, args.as_slice()) {
                (Function::Min, &[a, b]) => a.min(b),
                (Function::Max, &[a, b]) => a.max(b),
                (Function::Clamp, &[x, low, high]) => {
                    if low > high {
                        let why = format!("clamp between {low} and {high}: nothing lies there");
                        return Err(ExprError::Argument(why));
                    }
                    x.clamp(low, high)
                }
                (Function::FloorQ, &[x, step]) => x.to_step(step, false)?,
                (Function::CeilQ, &[x, step]) => x.to_step(step, true)?,
                _ => return Err(ExprError::Argument(format!("{function:?} takes others"))),
            }
        }
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Number(i64),
    Name(String),
    Op(Op),
    Open,
    Close,
    Comma,
}

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() || c.is_ascii_alphabetic() || c == '_' {
            let mut word = String::new();
            while let Some(&c) = chars.peek()
                && (c.is_ascii_alphanumeric() || c == '_')
            {
                word.push(c);
                chars.next();
            }
            tokens.push(if c.is_ascii_digit() {
                let number = word.parse();
                Token::Number(number.map_err(|_| format!("`{word}` is no whole number"))?)
            } else {
                Token::Name(word)
            });
            continue;
        }
        chars.next();
        let mut then = |next: char| chars.next_if_eq(&next).is_some();
        tokens.push(match c {
            ' ' | '\t' => continue,
            '+' => Token::Op(Op::Add),
            '-' => Token::Op(Op::Sub),
            '*' => Token::Op(Op::Mul),
            '/' => Token::Op(Op::Div),
            '<' if then('=') => Token::Op(Op::AtMost),
            '<' => Token::Op(Op::Less),
            '>' if then('=') => Token::Op(Op::AtLeast),
            '>' => Token::Op(Op::More),
            '=' if then('=') => Token::Op(Op::Equal),
            '!' if then('=') => Token::Op(Op::Differs),
            '(' => Token::Open,
            ')' => Token::Close,
            ',' => Token::Comma,
            other => return Err(format!("`{other}` means nothing here")),
        });
    }
    Ok(tokens)
}

struct Reader<'a> {
    tokens: &'a [Token],
    at: usize,
    depth: u32,
}

impl Reader<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn take(&mut self, token: &Token) -> bool {
        let there = self.peek() == Some(token);
        self.at += usize::from(there);
        there
    }

    /// The operator that comes next, if it is one of `ops`.
    fn op(&mut self, ops: &[Op]) -> Option<Op> {
        let &op = ops
            .iter()
            .find(|&&op| self.peek() == Some(&Token::Op(op)))?;
        self.at += 1;
        Some(op)
    }

    fn comparison(&mut self) -> Result<Node, String> {
        use Op::{AtLeast, AtMost, Differs, Equal, Less, More};
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("it nests too deep".into());
        }
        let left = self.sum()?;
        let node = match self.op(&[Less, AtMost, More, AtLeast, Equal, Differs]) {
            Some(op) => Node::Pair(op, Box::new(left), Box::new(self.sum()?)),
            None => left,
        };
        self.depth -= 1;
        Ok(node)
    }

    fn sum(&mut self) -> Result<Node, String> {
        let mut left = self.product()?;
        while let Some(op) = self.op(&[Op::Add, Op::Sub]) {
            left = Node::Pair(op, Box::new(left), Box::new(self.product()?));
        }
        Ok(left)
    }

    fn product(&mut self) -> Result<Node, String> {
        let mut left = self.atom()?;
        while let Some(op) = self.op(&[Op::Mul, Op::Div]) {
            left = Node::Pair(op, Box::new(left), Box::new(self.atom()?));
        }
        Ok(left)
    }

    fn atom(&mut self) -> Result<Node, String> {
        let token = self.peek().cloned().ok_or("it ends too soon")?;
        self.at += 1;
        match token {
            Token::Number(n) => Ok(Node::Number(n)),
            Token::Op(Op::Sub) => {
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return Err("it nests too deep".into());
                }
                let inner = self.atom()?;
                self.depth -= 1;
                Ok(Node::Negate(Box::new(inner)))
            }
            Token::Open => {
                let inner = self.comparison()?;
                if self.take(&Token::Close) {
                    Ok(inner)
                } else {
                    Err("a `)` is missing".into())
                }
            }
            Token::Name(name) if self.take(&Token::Open) => {
                let (function, takes) =
                    Function::named(&name).ok_or_else(|| format!("there is no `{name}()`"))?;
                let mut args = vec![self.comparison()?];
                while self.take(&Token::Comma) {
                    args.push(self.comparison()?);
                }
                if !self.take(&Token::Close) {
                    return Err("a `)` is missing".into());
                }
                if args.len() != takes {
                    return Err(format!("`{name}` takes {takes} values, not {}", args.len()));
                }
                Ok(Node::Call(function, args))
            }
            Token::Name(name) => Ok(Node::Name(name)),
            other => Err(format!("{other:?} stands where a value belongs")),
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn value(text: &str) -> Result<String, ExprError> {
        let scope = BTreeMap::from([
            ("w".to_string(), Value::Number(Ratio::whole(20))),
            ("wide".to_string(), Value::Truth(true)),
        ]);
        Ok(Expr::parse(text)?.eval(&scope)?.to_string())
    }

    #[test]
    fn it_reckons_in_whole_numbers_and_fractions() {
        for (text, comes_to) in [
            ("1 + 2 * 3", "7"),
            ("(1 + 2) * 3", "9"),
            ("10 - 4 - 3", "3"),
            ("w / 3", "20/3"),
            ("w / 3 * 3", "20"),
            ("-w / -5", "4"),
            ("clamp(ceil_q(w / 3, 2), 4, 8)", "8"),
            ("floor_q(w / 3, 2)", "6"),
            ("floor_q(-7, 2)", "-8"),
            ("ceil_q(-7, 2)", "-6"),
            ("floor_q(1, 1 / 4)", "1"),
            ("min(w, 3) + max(1, 2)", "5"),
            ("w > 14", "true"),
            ("w <= 14", "false"),
            ("w / 3 != 6", "true"),
            ("wide", "true"),
        ] {
            assert_eq!(value(text).as_deref(), Ok(comes_to), "{text}");
        }
    }

    #[test]
    fn what_has_no_value_is_refused() {
        assert_eq!(value("w / (w - 20)"), Err(ExprError::DivisionByZero));
        assert_eq!(value("9223372036854775807 + 1"), Err(ExprError::Overflow));
        assert_eq!(
            value("9223372036854775807 * 9223372036854775807"),
            Err(ExprError::Overflow)
        );
        assert_eq!(value("v"), Err(ExprError::UnknownName("v".into())));
        for text in ["wide + 1", "clamp(w, 5, 4)", "floor_q(w, 0)"] {
            assert!(matches!(value(text), Err(ExprError::Argument(_))), "{text}");
        }
        let deep = format!("{}1{}", "(".repeat(500), ")".repeat(500));
        let minus = format!("{}1", "-".repeat(500));
        for text in [
            "",
            "1.5",
            "1 +",
            "(1",
            "1 2",
            "sin(w)",
            "min(1)",
            "w = 3",
            "a & b",
            "1 < 2 < 3",
            &deep,
            &minus,
        ] {
            assert!(
                matches!(value(text), Err(ExprError::Syntax { .. })),
                "{text}"
            );
        }
    }

    #[test]
    fn it_knows_what_it_refers_to() {
        let expr = Expr::parse("clamp(-a, b + 1, a) > c").expect("an expression");
        assert_eq!(expr.names(), BTreeSet::from(["a", "b", "c"]));
    }
}
