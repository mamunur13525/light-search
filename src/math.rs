use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct MathEval {
    pub expression: String,
    pub value: f64,
    pub formatted: String,
}

#[derive(Debug, Clone)]
pub struct UnitConversion {
    pub amount: f64,
    pub from: String,
    pub to: String,
    pub formatted: String,
    pub category: &'static str,
}

pub fn evaluate_math(input: &str) -> Option<MathEval> {
    let raw = input.trim();
    if raw.is_empty() {
        return None;
    }

    // Handle "18% of 2450"
    let lower = raw.to_lowercase();
    if let Some((left, right)) = lower.split_once("% of ") {
        if let (Ok(pct), Ok(base)) = (left.trim().parse::<f64>(), right.trim().parse::<f64>()) {
            let val = (pct / 100.0) * base;
            return Some(format_math(raw, val));
        }
    }

    let has_signal = raw.chars().any(|c| "+-*/^%()".contains(c))
        || lower.starts_with("0x")
        || lower.starts_with("0b")
        || ["sqrt", "sin", "cos", "tan", "log", "ln", "abs", "pi"]
            .iter()
            .any(|k| lower.contains(k));
    if !has_signal {
        return None;
    }

    let tokens = tokenize(raw);
    if tokens.is_empty() {
        return None;
    }
    let mut pos = 0usize;
    let val = parse_expr(&tokens, &mut pos)?;
    if pos != tokens.len() || !val.is_finite() {
        return None;
    }
    Some(format_math(raw, val))
}

fn format_math(expression: &str, value: f64) -> MathEval {
    let rounded = if (value - value.round()).abs() < 1e-10 {
        value.round()
    } else {
        (value * 1_000_000.0).round() / 1_000_000.0
    };
    let formatted = if (rounded - rounded.trunc()).abs() < 1e-10 {
        format!("{}", rounded as i64)
    } else {
        format!("{:.6}", rounded)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    };
    MathEval {
        expression: expression.to_string(),
        value: rounded,
        formatted,
    }
}

fn tokenize(input: &str) -> Vec<String> {
    let chars: Vec<char> = input.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if "+-*/^%()".contains(ch) {
            out.push(ch.to_string());
            i += 1;
            continue;
        }
        if ch == '0' && i + 1 < chars.len() && (chars[i + 1] == 'x' || chars[i + 1] == 'X') {
            let start = i;
            i += 2;
            while i < chars.len() && chars[i].is_ascii_hexdigit() {
                i += 1;
            }
            out.push(chars[start..i].iter().collect());
            continue;
        }
        if ch == '0' && i + 1 < chars.len() && (chars[i + 1] == 'b' || chars[i + 1] == 'B') {
            let start = i;
            i += 2;
            while i < chars.len() && (chars[i] == '0' || chars[i] == '1') {
                i += 1;
            }
            out.push(chars[start..i].iter().collect());
            continue;
        }
        if ch.is_ascii_digit() || ch == '.' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            out.push(chars[start..i].iter().collect());
            continue;
        }
        if ch.is_ascii_alphabetic() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_alphabetic() {
                i += 1;
            }
            out.push(chars[start..i].iter().collect());
            continue;
        }
        return Vec::new();
    }
    out
}

fn parse_expr(tokens: &[String], pos: &mut usize) -> Option<f64> {
    let mut left = parse_term(tokens, pos)?;
    while *pos < tokens.len() && (tokens[*pos] == "+" || tokens[*pos] == "-") {
        let op = tokens[*pos].as_str();
        *pos += 1;
        let right = parse_term(tokens, pos)?;
        left = if op == "+" { left + right } else { left - right };
    }
    Some(left)
}

fn parse_term(tokens: &[String], pos: &mut usize) -> Option<f64> {
    let mut left = parse_power(tokens, pos)?;
    while *pos < tokens.len() && (tokens[*pos] == "*" || tokens[*pos] == "/" || tokens[*pos] == "%") {
        let op = tokens[*pos].as_str();
        *pos += 1;
        let right = parse_power(tokens, pos)?;
        match op {
            "*" => left *= right,
            "/" => {
                if right == 0.0 {
                    return None;
                }
                left /= right;
            }
            _ => left %= right,
        }
    }
    Some(left)
}

fn parse_power(tokens: &[String], pos: &mut usize) -> Option<f64> {
    let base = parse_unary(tokens, pos)?;
    if *pos < tokens.len() && tokens[*pos] == "^" {
        *pos += 1;
        let exp = parse_power(tokens, pos)?;
        return Some(base.powf(exp));
    }
    Some(base)
}

fn parse_unary(tokens: &[String], pos: &mut usize) -> Option<f64> {
    if *pos < tokens.len() && tokens[*pos] == "-" {
        *pos += 1;
        return Some(-parse_unary(tokens, pos)?);
    }
    if *pos < tokens.len() && tokens[*pos] == "+" {
        *pos += 1;
        return parse_unary(tokens, pos);
    }
    parse_primary(tokens, pos)
}

fn parse_primary(tokens: &[String], pos: &mut usize) -> Option<f64> {
    let tok = tokens.get(*pos)?.clone();
    if tok == "(" {
        *pos += 1;
        let val = parse_expr(tokens, pos)?;
        if tokens.get(*pos)?.as_str() != ")" {
            return None;
        }
        *pos += 1;
        return Some(val);
    }

    let lower = tok.to_lowercase();
    if matches!(
        lower.as_str(),
        "sqrt" | "sin" | "cos" | "tan" | "log" | "ln" | "abs" | "round" | "floor" | "ceil"
    ) {
        *pos += 1;
        if tokens.get(*pos)?.as_str() != "(" {
            return None;
        }
        *pos += 1;
        let arg = parse_expr(tokens, pos)?;
        if tokens.get(*pos)?.as_str() != ")" {
            return None;
        }
        *pos += 1;
        return Some(match lower.as_str() {
            "sqrt" => arg.sqrt(),
            "sin" => arg.sin(),
            "cos" => arg.cos(),
            "tan" => arg.tan(),
            "log" => arg.log10(),
            "ln" => arg.ln(),
            "abs" => arg.abs(),
            "round" => arg.round(),
            "floor" => arg.floor(),
            "ceil" => arg.ceil(),
            _ => return None,
        });
    }

    *pos += 1;
    if lower == "pi" {
        return Some(std::f64::consts::PI);
    }
    if lower == "e" {
        return Some(std::f64::consts::E);
    }
    if let Some(hex) = lower.strip_prefix("0x") {
        return i64::from_str_radix(hex, 16).ok().map(|v| v as f64);
    }
    if let Some(bin) = lower.strip_prefix("0b") {
        return i64::from_str_radix(bin, 2).ok().map(|v| v as f64);
    }
    tok.parse::<f64>().ok()
}

pub fn parse_unit_conversion(input: &str) -> Option<UnitConversion> {
    let parts: Vec<&str> = input.split_whitespace().collect();
    if parts.len() != 4 {
        return None;
    }
    if !matches!(parts[2].to_lowercase().as_str(), "to" | "in" | "->") {
        return None;
    }
    let amount: f64 = parts[0].parse().ok()?;
    let from = parts[1].trim_start_matches('°').to_lowercase();
    let to = parts[3].trim_start_matches('°').to_lowercase();

    // Temperature
    let temp = |u: &str| match u {
        "c" | "celsius" => Some("°C"),
        "f" | "fahrenheit" => Some("°F"),
        "k" | "kelvin" => Some("K"),
        _ => None,
    };
    if let (Some(tf), Some(tt)) = (temp(&from), temp(&to)) {
        let c = match tf {
            "°F" => (amount - 32.0) * 5.0 / 9.0,
            "K" => amount - 273.15,
            _ => amount,
        };
        let res = match tt {
            "°F" => c * 9.0 / 5.0 + 32.0,
            "K" => c + 273.15,
            _ => c,
        };
        return Some(UnitConversion {
            amount,
            from: tf.into(),
            to: tt.into(),
            formatted: format!("{:.2} {}", res, tt),
            category: "Temperature",
        });
    }

    let tables: [(&str, HashMap<&str, f64>); 5] = [
        ("Length", HashMap::from([
            ("mm", 0.001), ("cm", 0.01), ("m", 1.0), ("km", 1000.0),
            ("in", 0.0254), ("ft", 0.3048), ("yd", 0.9144), ("mi", 1609.344),
        ])),
        ("Mass", HashMap::from([
            ("mg", 0.001), ("g", 1.0), ("kg", 1000.0),
            ("oz", 28.349523), ("lb", 453.59237), ("lbs", 453.59237),
        ])),
        ("Data", HashMap::from([
            ("b", 1.0), ("kb", 1e3), ("mb", 1e6), ("gb", 1e9), ("tb", 1e12),
            ("kib", 1024.0), ("mib", 1048576.0), ("gib", 1073741824.0),
        ])),
        ("Time", HashMap::from([
            ("ms", 0.001), ("s", 1.0), ("sec", 1.0), ("min", 60.0),
            ("h", 3600.0), ("hr", 3600.0), ("hours", 3600.0), ("d", 86400.0), ("days", 86400.0),
        ])),
        ("Speed", HashMap::from([
            ("mps", 1.0), ("kmh", 1.0 / 3.6), ("kph", 1.0 / 3.6), ("mph", 0.44704), ("knots", 0.514444),
        ])),
    ];

    for (category, map) in tables {
        if let (Some(&a), Some(&b)) = (map.get(from.as_str()), map.get(to.as_str())) {
            let res = amount * a / b;
            let formatted = format!("{:.4}", res)
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string();
            return Some(UnitConversion {
                amount,
                from,
                to: to.clone(),
                formatted: format!("{} {}", formatted, to),
                category,
            });
        }
    }

    None
}
