//! What a production cell holds: values with JavaScript's coercion rules.

/// Cells start as the number 0.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Undefined,
    Number(f64),
    String(String),
}

impl Value {
    /// `value + 1`: arithmetic, unless it is a string, when it joins.
    pub fn increment(&self) -> Self {
        match self {
            Self::String(text) => Self::String(format!("{text}1")),
            _ => Self::Number(self.to_number() + 1.0),
        }
    }

    /// `value - 1`: always arithmetic, even on strings.
    pub fn decrement(&self) -> Self {
        Self::Number(self.to_number() - 1.0)
    }

    /// As in JavaScript, `"0"` is true.
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Undefined => false,
            Self::Number(number) => *number != 0.0 && !number.is_nan(),
            Self::String(text) => !text.is_empty(),
        }
    }

    /// `Number(value)`.
    pub fn to_number(&self) -> f64 {
        match self {
            Self::Undefined => f64::NAN,
            Self::Number(number) => *number,
            Self::String(text) => string_to_number(text.trim()),
        }
    }

    /// What `.` prints. Numbers become characters, so that plain Brainfuck
    /// programs still work, using `String.fromCharCode`. Values with no
    /// character print their names.
    pub fn to_output(&self) -> String {
        match self {
            Self::Undefined => "undefined".to_string(),
            Self::Number(number) if number.is_nan() => "NaN".to_string(),
            Self::Number(number) if number.is_infinite() => if *number > 0.0 {
                "Infinity"
            } else {
                "-Infinity"
            }
            .to_string(),
            Self::Number(number) => {
                let code = number.trunc().rem_euclid(65536.0) as u32;
                // Half of a surrogate pair is not a character on its own.
                char::from_u32(code)
                    .unwrap_or(char::REPLACEMENT_CHARACTER)
                    .to_string()
            }
            Self::String(text) => text.clone(),
        }
    }

    /// As `to_output`, but nothing at all if the value is falsy.
    pub fn to_output_if_truthy(&self) -> String {
        if self.is_truthy() {
            self.to_output()
        } else {
            String::new()
        }
    }
}

fn string_to_number(text: &str) -> f64 {
    let prefix = text.get(..2).map(str::to_ascii_lowercase);
    let radix = match prefix.as_deref() {
        Some("0x") => 16,
        Some("0o") => 8,
        Some("0b") => 2,
        _ => 10,
    };
    if radix != 10 {
        // Accumulated by hand because the number may be too big for an integer.
        let digits = &text[2..];
        return digits
            .chars()
            .map(|digit| digit.to_digit(radix).map_or(f64::NAN, f64::from))
            .reduce(|total, digit| total * f64::from(radix) + digit)
            .unwrap_or(f64::NAN);
    }
    match text {
        "" => 0.0,
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        // Rust also accepts spellings such as "inf", which JavaScript does not.
        _ if text.contains(|c: char| c.is_ascii_alphabetic() && !matches!(c, 'e' | 'E')) => {
            f64::NAN
        }
        _ => text.parse().unwrap_or(f64::NAN),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn string(text: &str) -> Value {
        Value::String(text.to_string())
    }

    #[test]
    fn increment() {
        assert_eq!(string("9").increment(), string("91"));
        assert_eq!(Value::Number(255.0).increment(), Value::Number(256.0));
        assert!(Value::Undefined.increment().to_number().is_nan());
    }

    #[test]
    fn decrement() {
        assert_eq!(string("9").decrement(), Value::Number(8.0));
        assert_eq!(string("").decrement(), Value::Number(-1.0));
        assert!(string("abc").decrement().to_number().is_nan());
    }

    #[test]
    fn truthiness() {
        for value in [string("0"), string(" "), Value::Number(-1.0)] {
            assert!(value.is_truthy(), "{value:?}");
        }
        for value in [
            string(""),
            Value::Number(0.0),
            Value::Number(f64::NAN),
            Value::Undefined,
        ] {
            assert!(!value.is_truthy(), "{value:?}");
        }
    }

    #[test]
    fn strings_convert_as_in_javascript() {
        for (text, number) in [
            ("", 0.0),
            ("  \n", 0.0),
            (" 12 ", 12.0),
            ("-1.5e2", -150.0),
            ("0x1F", 31.0),
            ("0b101", 5.0),
            ("Infinity", f64::INFINITY),
        ] {
            assert_eq!(string(text).to_number(), number, "{text:?}");
        }
        for text in ["1px", "inf", "nan", "infinity", "0x", "0xg", "1 2", "é"] {
            assert!(string(text).to_number().is_nan(), "{text:?}");
        }
    }

    #[test]
    fn numbers_print_as_characters() {
        assert_eq!(Value::Number(65.9).to_output(), "A");
        assert_eq!(Value::Number(65536.0 + 65.0).to_output(), "A");
        assert_eq!(Value::Number(55296.0).to_output(), "\u{fffd}");
        assert_eq!(Value::Number(f64::NAN).to_output(), "NaN");
        assert_eq!(Value::Number(f64::NEG_INFINITY).to_output(), "-Infinity");
    }
}
