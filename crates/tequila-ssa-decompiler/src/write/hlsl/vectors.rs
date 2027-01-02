//! Vectors as an author writes them. The console has scalars only: what the
//! source computed on `v.xyz` comes back as three lines or three expressions
//! that differ in the component and in nothing else. Such texts are laid on
//! top of each other: `a.x - 1`, `a.y - 1` is `a.xy - 1`.

use super::expr::{ATOM, CHOICE, Text, UNARY};
use super::*;

/// A piece of an expression.
#[derive(Debug, Clone, PartialEq)]
enum Token {
    /// `base.x`
    Part(String, char),
    Number(String),
    /// A name with all that hangs on it, `b0[i].f_2.xy`.
    Name(String),
    Sign(&'static str),
}

const SIGNS: [&str; 30] = [
    "&&", "||", "<<", ">>", "<=", ">=", "==", "!=", "(", ")", "[", "]", ",", "+", "-", "*", "/", "%", "&", "|", "^", "~",
    "!", "<", ">", "?", ":", "=", "{", "}",
];

/// Functions that take a vector component by component.
const EACH: [&str; 40] = [
    "abs", "asfloat", "asfloat16", "asint", "asuint", "asuint16", "ceil", "clamp", "cos", "countbits", "ddx_coarse",
    "ddx_fine", "ddy_coarse", "ddy_fine", "exp", "exp2", "f16tof32", "f32tof16", "firstbithigh", "firstbitlow", "floor",
    "fma", "frac", "isfinite", "isinf", "isnan", "ldexp", "lerp", "log2", "mad", "max", "min", "pow", "reversebits",
    "round", "rsqrt", "saturate", "sign", "sin", "sqrt",
];

const TYPES: [&str; 7] = ["bool", "float", "float16_t", "int", "int16_t", "uint", "uint16_t"];

fn tokens(text: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let mut rest = text;
    let word = |s: &str| s.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(s.len());
    while let Some(c) = rest.chars().next() {
        if c == ' ' {
            rest = &rest[1..];
        } else if c.is_ascii_digit() {
            let sign = |i: usize, c: char| matches!(c, '-' | '+') && rest[..i].ends_with('e') && !rest.starts_with("0x");
            let more = |(i, c): (usize, char)| !(c.is_alphanumeric() || c == '.' || sign(i, c));
            let end = rest.char_indices().find(|&x| more(x)).map_or(rest.len(), |x| x.0);
            out.push(Token::Number(rest[..end].into()));
            rest = &rest[end..];
        } else if c.is_alphabetic() || c == '_' {
            let mut end = word(rest);
            let mut last = 0;
            loop {
                let more = &rest[end..];
                if let Some(part) = more.strip_prefix('.') {
                    last = end;
                    end += 1 + word(part);
                } else if more.starts_with('[') {
                    let mut deep = 0;
                    let close = more.find(|c| {
                        deep += i32::from(c == '[') - i32::from(c == ']');
                        deep == 0
                    });
                    (last, end) = (0, end + close? + 1);
                } else {
                    break;
                }
            }
            // A component of what a function gives.
            if rest[end..].starts_with('(') {
                let mut deep = 0;
                let close = rest[end..].find(|c| {
                    deep += i32::from(c == '(') - i32::from(c == ')');
                    deep == 0
                })?;
                let after = &rest[end + close + 1..];
                let part = after.strip_prefix('.').map(|p| &p[..word(p)]);
                if part.is_some_and(|p| matches!(p, "x" | "y" | "z" | "w")) {
                    (last, end) = (end + close + 1, end + close + 3);
                }
            }
            let (all, tail) = rest.split_at(end);
            let part = if last > 0 { &all[last + 1..] } else { "" };
            out.push(match part {
                "x" | "y" | "z" | "w" => Token::Part(all[..last].into(), part.chars().next()?),
                _ => Token::Name(all.into()),
            });
            rest = tail;
        } else {
            let sign = SIGNS.into_iter().find(|s| rest.starts_with(s))?;
            out.push(Token::Sign(sign));
            rest = &rest[sign.len()..];
        }
    }
    Some(out)
}

/// The text with one name put for another.
pub(super) fn renamed(text: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    let part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.');
    while let Some(at) = rest.find(from) {
        let (before, after) = (&rest[..at], &rest[at + from.len()..]);
        out.push_str(before);
        out.push_str(if before.ends_with(part) || after.starts_with(part) { from } else { to });
        rest = after;
    }
    out + rest
}

/// The end of the unary expression that starts at `i`.
fn unary_end(t: &[Token], mut i: usize) -> usize {
    while matches!(t.get(i), Some(Token::Sign("-" | "~" | "!"))) {
        i += 1;
    }
    let open = match t.get(i) {
        Some(Token::Sign("(")) => i,
        Some(Token::Name(_)) if t.get(i + 1) == Some(&Token::Sign("(")) => i + 1,
        _ => return i + 1,
    };
    let mut deep = 0;
    for (k, x) in t.iter().enumerate().skip(open) {
        deep += i32::from(*x == Token::Sign("(")) - i32::from(*x == Token::Sign(")"));
        if deep == 0 {
            // A cast: what it casts belongs to it.
            let cast = k == open + 2 && matches!(&t[open + 1], Token::Name(n) if TYPES.contains(&n.as_str()));
            return if cast { unary_end(t, k + 1) } else { k + 1 };
        }
    }
    t.len()
}

/// The one text of which `texts` are the components, or `None`. `wide` gives
/// the width of a variable that is a vector. The letters are those of the
/// first operand that differs.
pub(super) fn laid(texts: &[String], wide: impl Fn(&str) -> Option<u8>) -> Option<(String, Vec<char>)> {
    let all = texts.iter().map(|t| tokens(t)).collect::<Option<Vec<_>>>()?;
    let (first, n) = (&all[0], all.len());
    if !(2..=4).contains(&n) || all.iter().any(|t| t.len() != first.len()) {
        return None;
    }
    let mut out: Vec<String> = Vec::with_capacity(first.len());
    let mut differs = vec![false; first.len()];
    let mut letters = None;
    for (k, one) in first.iter().enumerate() {
        let here = || all.iter().map(|t| &t[k]);
        let plain = |t: &Token| match t {
            Token::Part(b, c) => format!("{b}.{c}"),
            Token::Number(s) | Token::Name(s) => s.clone(),
            Token::Sign(s) => (*s).to_string(),
        };
        if here().all(|t| t == one) {
            out.push(plain(one));
            continue;
        }
        differs[k] = true;
        out.push(match one {
            Token::Part(base, _) => {
                let part = |t: &Token| if let Token::Part(b, c) = t { (b == base).then_some(*c) } else { None };
                let own = here().map(part).collect::<Option<Vec<char>>>()?;
                if (0..n).any(|i| own[..i].contains(&own[i])) {
                    return None;
                }
                let text: String = own.iter().collect();
                letters.get_or_insert(own);
                if text == "xyzw"[..n] && wide(base) == Some(n as u8) { base.clone() } else { format!("{base}.{text}") }
            }
            Token::Number(a) => {
                let float = |s: &str| !s.starts_with("0x") && s.contains(['.', 'e']);
                let list = here().map(|t| if let Token::Number(s) = t { Some(s.as_str()) } else { None });
                let list = list.collect::<Option<Vec<_>>>()?;
                if list.iter().any(|s| float(s) != float(a)) {
                    return None;
                }
                format!("{}{n}({})", if float(a) { "float" } else { "uint" }, list.join(", "))
            }
            _ => return None,
        });
    }
    let letters = letters?;
    if first.iter().any(|t| matches!(t, Token::Sign("&&" | "||" | "[" | "{" | "="))) {
        return None;
    }
    // One answer may choose between vectors, but several take `select`.
    let mut starts = vec![0];
    for (k, t) in first.iter().enumerate() {
        match t {
            Token::Sign("(") => starts.push(k + 1),
            Token::Sign(")") => {
                starts.pop();
            }
            Token::Sign("," | ":") => *starts.last_mut()? = k + 1,
            Token::Sign("?") if differs[*starts.last()?..k].contains(&true) => return None,
            _ => {}
        }
    }
    // What stands in brackets after a name is given to a function.
    let mut calls: Vec<bool> = vec![];
    for (k, t) in first.iter().enumerate() {
        match t {
            Token::Sign("(") => calls.push(match k.checked_sub(1).map(|i| &first[i]) {
                Some(Token::Name(f)) => EACH.contains(&f.as_str()),
                _ => true,
            }),
            Token::Sign(")") => {
                calls.pop();
            }
            _ if differs[k] && calls.contains(&false) => return None,
            _ => {}
        }
        // A cast gives a vector where its operand is one.
        if let (Some([Token::Sign("("), Token::Name(ty), Token::Sign(")")]), false) =
            (first.get(k..k + 3), matches!(k.checked_sub(1).map(|i| &first[i]), Some(Token::Name(_))))
            && TYPES.contains(&ty.as_str())
            && differs[k + 3..unary_end(first, k + 3).min(first.len())].contains(&true)
        {
            out[k + 1] = format!("{ty}{n}");
        }
    }
    Some((joined(first, &out), letters))
}

/// The pieces with the spaces an expression has.
fn joined(kinds: &[Token], pieces: &[String]) -> String {
    let mut out = String::new();
    for (k, piece) in pieces.iter().enumerate() {
        let operand = |t: &Token| matches!(t, Token::Part(..) | Token::Number(_) | Token::Name(_) | Token::Sign(")"));
        // After a cast a sign is the operand's own.
        let cast = k >= 3 && matches!(&kinds[k - 3..k], [Token::Sign("("), Token::Name(n), Token::Sign(")")] if TYPES.contains(&n.as_str()));
        let two = k > 0 && operand(&kinds[k - 1]) && !cast;
        match &kinds[k] {
            Token::Sign(",") => out.push_str(", "),
            Token::Sign(s) if !matches!(*s, "(" | ")" | "~" | "!") && two => {
                out.push(' ');
                out.push_str(piece);
                out.push(' ');
            }
            _ => out.push_str(piece),
        }
    }
    out
}

impl Writer<'_> {
    /// The vectors that stand before the first line: the variables made of
    /// joins and the fields of the constant buffers.
    pub(super) fn widths(&mut self) {
        for name in self.called.values().filter_map(|c| c.split_once('.')) {
            *self.wide.entry(name.0.into()).or_default() += 1;
        }
        let joins = self.p.joins.iter().enumerate().filter(|(_, ty)| ty.width > 1);
        self.wide.extend(joins.map(|(j, ty)| (join_name(Join(j as u32)), ty.width)));
        for (r, told) in self.p.resources.iter().zip(&self.told).filter(|(r, t)| r.class == crate::clean::Class::Constants && !t.rows) {
            for f in r.layout.iter().filter(|f| f.array.is_none()) {
                if let crate::clean::FieldShape::Vector(n) = f.shape {
                    self.wide.insert(format!("{}_{}", told.name(), f.at / 4), n);
                }
            }
        }
    }

    pub(super) fn width_of(&self, name: &str) -> Option<u8> {
        if matches!(name, "id" | "thread" | "group") { Some(3) } else { self.wide.get(name).or(self.calls.borrow().get(name)).copied() }
    }

    /// The values as one expression on vectors.
    fn lay(&self, all: &[Value]) -> Result<Option<(String, u8)>, Unwritten> {
        if let Some(t) = self.swizzle(all)? {
            return Ok(Some((t, ATOM)));
        }
        let texts = all.iter().map(|&v| self.text(v, CHOICE)).collect::<Result<Vec<_>, _>>()?;
        let Some((t, _)) = laid(&texts, |n| self.width_of(n)) else { return Ok(None) };
        Ok(Some((t, self.named(all[0])?.1)))
    }

    /// The vector of some values.
    pub(super) fn composed(&self, all: &[Value]) -> Text {
        if let [one] = all {
            return self.named(*one);
        }
        if self.pc.is_some() {
            return self.pc_vector(all);
        }
        if let Some(t) = self.lay(all)? {
            return Ok(t);
        }
        // A list may be all of one vector and more.
        let name = type_name(Ty::of(self.p.ty(all[0]).scalar, all.len() as u8));
        for n in (2..all.len()).rev() {
            if let Some((t, _)) = self.lay(&all[..n])? {
                let rest = all[n..].iter().map(|&v| self.text(v, CHOICE)).collect::<Result<Vec<_>, _>>()?;
                return Ok((format!("{name}({t}, {})", rest.join(", ")), ATOM));
            }
        }
        let same = |&v: &Value| self.p.constant(v).is_some() && self.p.constant(v) == self.p.constant(all[0]);
        if all.iter().all(same) {
            return Ok((format!("({name}){}", self.text(all[0], UNARY)?), UNARY));
        }
        let parts = all.iter().map(|&v| self.text(v, CHOICE)).collect::<Result<Vec<_>, _>>()?;
        let word = |t: &str| t.chars().all(|c| c.is_alphanumeric() || c == '_');
        if word(&parts[0]) && parts.iter().all(|t| *t == parts[0]) {
            return Ok((format!("{}.{}", parts[0], "x".repeat(all.len())), ATOM));
        }
        Ok((format!("{name}({})", parts.join(", ")), ATOM))
    }

    pub(super) fn vector(&self, all: &[Value]) -> Result<String, Unwritten> {
        Ok(self.composed(all)?.0)
    }

    /// Whether the text of `v` could be written here.
    fn ready(&self, v: Value) -> bool {
        let d = self.p.def(v);
        match d.op {
            _ if self.name.contains_key(&v) => true,
            Op::Constant(_) | Op::Input(_) => true,
            Op::Join(_) => self.alias[v.0 as usize],
            _ => self.inline(v) && self.operands_ready(v),
        }
    }

    fn operands_ready(&self, v: Value) -> bool {
        let mut all = true;
        self.p.each_arg(v, |a| all &= self.ready(a));
        all
    }

    /// Whether the line is written already, with an earlier one, or writes it
    /// now with those further down that are its other components.
    pub(super) fn grouped(&mut self, b: Body, i: usize, deep: usize, out: &mut String) -> Result<bool, Unwritten> {
        let lines = self.p.body(b);
        let v = match lines[i] {
            Stmt::Let(v) => v,
            Stmt::Set(..) => {
                self.set(b, i, deep, out)?;
                return Ok(true);
            }
            _ => return Ok(false),
        };
        if self.name.contains_key(&v) {
            return Ok(true);
        }
        let d = self.p.def(v);
        let own_line = |w: &Self, v: Value| {
            let d = w.p.def(v);
            let read = matches!(d.op, Op::Access(_) | Op::Constant(_) | Op::Input(_) | Op::Part(_) | Op::Vector);
            d.op.pure() && !read && !d.precise && d.ty.width == 1 && !w.inline(v)
        };
        if !own_line(self, v) || !self.operands_ready(v) {
            return Ok(false);
        }
        let shape = |v: Value| self.p.def(v).args.map(|a| if a == Value::NONE { None } else { Some(self.p.ty(a)) });
        let first = self.expr(v)?.0;
        let (mut members, mut texts) = (vec![v], vec![first]);
        for s in &lines[i + 1..] {
            let w = match *s {
                Stmt::Let(w) => w,
                Stmt::Do(_) => continue,
                _ => break,
            };
            let e = self.p.def(w);
            if members.len() == 4 {
                break;
            }
            if (e.op, e.ty) != (d.op, d.ty) || shape(w) != shape(v) || self.name.contains_key(&w) {
                continue;
            }
            if !own_line(self, w) || !self.operands_ready(w) {
                continue;
            }
            texts.push(self.expr(w)?.0);
            if laid(&texts, |_| None).is_some() {
                members.push(w);
            } else {
                texts.pop();
            }
        }
        let Some((_, letters)) = laid(&texts, |_| None) else { return Ok(false) };
        let mut order: Vec<usize> = (0..members.len()).collect();
        order.sort_by_key(|&k| "xyzw".find(letters[k]));
        let texts: Vec<String> = order.iter().map(|&k| texts[k].clone()).collect();
        let Some((text, _)) = laid(&texts, |n| self.width_of(n)) else { return Ok(false) };
        let (name, n) = (format!("v{}", self.name.len()), members.len());
        let _ = writeln!(out, "{}{} {name} = {text};", "    ".repeat(deep), type_name(Ty::of(d.ty.scalar, n as u8)));
        for (part, &k) in "xyzw".chars().zip(&order) {
            self.name.insert(members[k], format!("{name}.{part}"));
        }
        self.wide.insert(name, n as u8);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::laid;

    fn one(texts: &[&str]) -> Option<String> {
        let texts: Vec<String> = texts.iter().map(|t| t.to_string()).collect();
        laid(&texts, |n| (n == "v3").then_some(3)).map(|x| x.0)
    }

    #[test]
    fn components_become_a_vector() {
        assert_eq!(one(&["id.x - 1", "id.y - 1"]).as_deref(), Some("id.xy - 1"));
        assert_eq!(one(&["(float)v3.x * -2.0", "(float)v3.y * -2.0", "(float)v3.z * -2.0"]).as_deref(), Some("(float3)v3 * -2.0"));
        assert_eq!(one(&["max(a.x, 1e-5) + b", "max(a.z, 1e-5) + b"]).as_deref(), Some("max(a.xz, 1e-5) + b"));
        assert_eq!(one(&["(float)n * a.x", "(float)n * a.y"]).as_deref(), Some("(float)n * a.xy"));
        assert_eq!(one(&["a.x * 2.0", "a.y * 3.0"]).as_deref(), Some("a.xy * float2(2.0, 3.0)"));
        assert_eq!(one(&["b0[i].f_2.x - (-a.x)", "b0[i].f_2.y - (-a.y)"]).as_deref(), Some("b0[i].f_2.xy - (-a.xy)"));
    }

    #[test]
    fn what_differs_otherwise_stays() {
        // Another row, another function, a choice, a sum over components.
        assert_eq!(one(&["b0[id.x].x", "b0[id.y].y"]), None);
        assert_eq!(one(&["sin(a.x)", "cos(a.y)"]), None);
        assert_eq!(one(&["a.x > 0.0 ? b : c", "a.y > 0.0 ? b : c"]), None);
        assert_eq!(one(&["n > 0.0 ? a.x : c", "n > 0.0 ? a.y : c"]).as_deref(), Some("n > 0.0 ? a.xy : c"));
        assert_eq!(one(&["dot(float2(a.x, b), c)", "dot(float2(a.y, b), c)"]), None);
        assert_eq!(one(&["n * 2.0", "n * 3.0"]), None);
        assert_eq!(one(&["a.x * b.x", "a.y * b.y", "a.z * b.y"]), None);
    }
}
