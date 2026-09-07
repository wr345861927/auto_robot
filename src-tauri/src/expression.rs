//! Deliberately small expression language. Never evaluates user code.
use crate::util::Result;
use serde_json::{json, Value};
#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Text(String),
    Name(String),
    Op(String),
    Left,
    Right,
    End,
}
fn lex(input: &str) -> Result<Vec<Token>> {
    if input.len() > 4096 {
        return Err("表达式最多 4096 字符".into());
    }
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut tokens = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || c == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
            let start = i;
            i += 1;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            tokens.push(Token::Number(
                chars[start..i]
                    .iter()
                    .collect::<String>()
                    .parse()
                    .map_err(|_| "数字格式无效")?,
            ));
            continue;
        }
        if c == '\'' || c == '"' {
            let quote = c;
            i += 1;
            let mut text = String::new();
            while i < chars.len() && chars[i] != quote {
                if chars[i] == '\\' {
                    i += 1;
                    if i >= chars.len() {
                        return Err("字符串转义无效".into());
                    }
                }
                text.push(chars[i]);
                i += 1;
            }
            if i == chars.len() {
                return Err("字符串缺少结束引号".into());
            }
            i += 1;
            tokens.push(Token::Text(text));
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            i += 1;
            while i < chars.len()
                && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.')
            {
                i += 1;
            }
            let name: String = chars[start..i].iter().collect();
            tokens.push(match name.as_str() {
                "AND" | "and" => Token::Op("&&".into()),
                "OR" | "or" => Token::Op("||".into()),
                _ => Token::Name(name),
            });
            continue;
        }
        if c == '(' {
            tokens.push(Token::Left);
            i += 1;
            continue;
        }
        if c == ')' {
            tokens.push(Token::Right);
            i += 1;
            continue;
        }
        let pair: String = chars[i..(i + 2).min(chars.len())].iter().collect();
        if ["&&", "||", "==", "!=", ">=", "<="].contains(&pair.as_str()) {
            tokens.push(Token::Op(pair));
            i += 2;
            continue;
        }
        if ['+', '-', '*', '/', '%', '>', '<', '!'].contains(&c) {
            tokens.push(Token::Op(c.to_string()));
            i += 1;
            continue;
        }
        return Err(format!("表达式含不支持的字符: {c}"));
    }
    tokens.push(Token::End);
    Ok(tokens)
}
pub fn truth(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Null => false,
        Value::Number(n) => n.as_f64().unwrap_or(0.0) != 0.0,
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}
fn resolve(vars: &Value, name: &str) -> Value {
    let mut v = vars;
    for key in name.split('.') {
        match v.get(key) {
            Some(next) => v = next,
            None => return Value::Null,
        }
    }
    v.clone()
}
struct Parser<'a> {
    tokens: Vec<Token>,
    index: usize,
    vars: &'a Value,
    skipping: bool,
}
impl Parser<'_> {
    fn expression(&mut self, min: u8) -> Result<Value> {
        let token = self.tokens.get(self.index).cloned().unwrap_or(Token::End);
        self.index += 1;
        let mut lhs = match token {
            Token::Number(n) => json!(n),
            Token::Text(t) => json!(t),
            Token::Name(n) => match n.as_str() {
                "true" => json!(true),
                "false" => json!(false),
                "null" => Value::Null,
                "exists" => {
                    if self.tokens.get(self.index) != Some(&Token::Left) {
                        return Err("exists 需要括号".into());
                    }
                    self.index += 1;
                    let v = self.expression(0)?;
                    self.close()?;
                    json!(!v.is_null())
                }
                _ => resolve(self.vars, &n),
            },
            Token::Left => {
                let v = self.expression(0)?;
                self.close()?;
                v
            }
            Token::Op(op) if ["!", "-", "+"].contains(&op.as_str()) => {
                let v = self.expression(7)?;
                if self.skipping {
                    Value::Null
                } else if op == "!" {
                    json!(!truth(&v))
                } else {
                    json!(if op == "-" { -number(&v)? } else { number(&v)? })
                }
            }
            _ => return Err("表达式缺少值".into()),
        };
        loop {
            let op = match self.tokens.get(self.index) {
                Some(Token::Op(op)) => op.clone(),
                _ => break,
            };
            let precedence = match op.as_str() {
                "||" => 1,
                "&&" => 2,
                "==" | "!=" => 3,
                ">" | "<" | ">=" | "<=" => 4,
                "+" | "-" => 5,
                "*" | "/" | "%" => 6,
                _ => break,
            };
            if precedence < min {
                break;
            }
            self.index += 1;
            let previous_skip = self.skipping;
            let short = (op == "&&" && !truth(&lhs)) || (op == "||" && truth(&lhs));
            self.skipping = previous_skip || short;
            let rhs = self.expression(precedence + 1)?;
            self.skipping = previous_skip;
            lhs = if previous_skip {
                Value::Null
            } else if short {
                json!(op == "||")
            } else {
                apply(&op, lhs, rhs)?
            };
        }
        Ok(lhs)
    }
    fn close(&mut self) -> Result<()> {
        if self.tokens.get(self.index) != Some(&Token::Right) {
            return Err("表达式缺少右括号".into());
        }
        self.index += 1;
        Ok(())
    }
}
fn number(v: &Value) -> Result<f64> {
    v.as_f64()
        .ok_or_else(|| "数值表达式遇到空值或非数字；请先检查 OCR 结果".into())
}
fn apply(op: &str, a: Value, b: Value) -> Result<Value> {
    let equal = match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    };
    Ok(match op {
        "&&" => json!(truth(&a) && truth(&b)),
        "||" => json!(truth(&a) || truth(&b)),
        "==" => json!(equal),
        "!=" => json!(!equal),
        "+" | "-" | "*" | "/" | "%" => {
            let x = number(&a)?;
            let y = number(&b)?;
            if (op == "/" || op == "%") && y == 0.0 {
                return Err("除数不能为零".into());
            }
            let n = match op {
                "+" => x + y,
                "-" => x - y,
                "*" => x * y,
                "/" => x / y,
                _ => x % y,
            };
            if !n.is_finite() {
                return Err("数值运算溢出".into());
            }
            json!(n)
        }
        ">" | "<" | ">=" | "<=" => {
            let order = if let (Some(x), Some(y)) = (a.as_str(), b.as_str()) {
                x.partial_cmp(y)
            } else {
                number(&a)?.partial_cmp(&number(&b)?)
            };
            json!(match op {
                ">" => order == Some(std::cmp::Ordering::Greater),
                "<" => order == Some(std::cmp::Ordering::Less),
                ">=" =>
                    order == Some(std::cmp::Ordering::Greater)
                        || order == Some(std::cmp::Ordering::Equal),
                _ =>
                    order == Some(std::cmp::Ordering::Less)
                        || order == Some(std::cmp::Ordering::Equal),
            })
        }
        _ => return Err("运算符不支持".into()),
    })
}
pub fn eval(input: &str, vars: &Value) -> Result<Value> {
    let mut p = Parser {
        tokens: lex(input)?,
        index: 0,
        vars,
        skipping: false,
    };
    let v = p.expression(0)?;
    if p.tokens.get(p.index) != Some(&Token::End) {
        return Err("表达式含多余字符".into());
    }
    Ok(v)
}
pub fn validate(input: &str) -> Result<()> {
    let tokens = lex(input)?;
    let mut vars = serde_json::Map::new();
    for t in &tokens {
        if let Token::Name(n) = t {
            let mut parts = n.split('.');
            if let Some(root) = parts.next() {
                vars.insert(root.into(), json!(1));
            }
        }
    }
    match eval(input, &Value::Object(vars)) {
        Err(e) if e.starts_with("数值表达式") => Ok(()),
        v => v.map(|_| ()),
    }
}
