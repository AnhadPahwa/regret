//! Works out spreadsheet formulas such as `=A1 * (B2 + 1) + SUM(C1:C9)`.
//!
//! There is no separate parser: each method reads one part of the formula and
//! returns its value. The methods call each other from the loosest operator to
//! the tightest, which is what makes `*` happen before `+`:
//!
//! ```text
//! sum     = product, then any number of (+ or -) product
//! product = factor, then any number of (* or /) factor
//! factor  = - factor, or a number, a cell, SUM(...), BUTTON(...), or ( sum )
//! ```
//!
//! A cell may hold another formula, so reading one can start all over again.
//! `known` remembers each cell's value, so that it is only worked out once, and
//! notices when a cell ends up needing itself.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use super::page::Kind;

/// The limits of the old `.xls` format.
const MAX_ROWS: u32 = 65_536;
const MAX_COLUMNS: u32 = 256;

/// How many brackets, minus signs and cells may be waiting for each other. Each
/// uses up some of the real stack.
const MAX_DEPTH: usize = 256;

/// Where a cell is, counting from 0. Ordered row by row, like a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    pub row: u32,
    pub column: u32,
}

impl Place {
    pub fn new(row: usize, column: usize) -> Option<Self> {
        let (row, column) = (u32::try_from(row).ok()?, u32::try_from(column).ok()?);
        (row < MAX_ROWS && column < MAX_COLUMNS).then_some(Self { row, column })
    }

    /// Reads a name such as `B12`. `None` if it does not look like one at all,
    /// or an error if it does but is off the sheet.
    pub fn parse(name: &str) -> Option<Result<Self, CellError>> {
        let digits = name.find(|c: char| !c.is_ascii_alphabetic())?;
        let (letters, digits) = name.split_at(digits);
        if letters.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        // Columns count A to Z, then AA to AZ and so on. Numbers too big to
        // hold are off the sheet anyway, so they can stick at the maximum.
        let column = letters.bytes().fold(0usize, |total, letter| {
            let letter = usize::from(letter.to_ascii_uppercase() - b'A') + 1;
            total.saturating_mul(26).saturating_add(letter)
        });
        let row = digits.parse().unwrap_or(usize::MAX);
        let place = row
            .checked_sub(1)
            .and_then(|row| Self::new(row, column - 1));
        Some(place.ok_or(CellError::Reference))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellError {
    /// Not a formula, or an unknown function.
    Name,
    /// A cell that is off the sheet.
    Reference,
    /// Arithmetic on text.
    Value,
    DivideByZero,
    /// Too big.
    Number,
    /// A cell that needs its own value.
    Circular,
    /// Nested more than `MAX_DEPTH` deep.
    TooDeep,
}

impl fmt::Display for CellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Name => "#NAME?",
            Self::Reference => "#REF!",
            Self::Value => "#VALUE!",
            Self::DivideByZero => "#DIV/0!",
            Self::Number => "#NUM!",
            Self::Circular => "#CIRC!",
            Self::TooDeep => "#CALC!",
        })
    }
}

/// What a cell comes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Empty,
    Number(f64),
    Text(String),
}

impl Content {
    fn to_number(&self) -> Result<f64, CellError> {
        match self {
            Self::Empty => Ok(0.0),
            Self::Number(number) => Ok(*number),
            Self::Text(_) => Err(CellError::Value),
        }
    }
}

impl fmt::Display for Content {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => Ok(()),
            // Adding 0 turns -0 into 0.
            Self::Number(number) => write!(f, "{}", number + 0.0),
            Self::Text(text) => f.write_str(text),
        }
    }
}

/// Reads a plain decimal number, and nothing that merely looks like one to Rust.
pub fn parse_number(text: &str) -> Option<f64> {
    if text.contains(|c: char| c.is_ascii_alphabetic() && !matches!(c, 'e' | 'E')) {
        return None;
    }
    text.parse().ok().filter(|number: &f64| number.is_finite())
}

/// What has been typed into each cell.
pub type Cells = BTreeMap<Place, String>;

/// Works out what one cell comes to.
pub fn cell(cells: &Cells, place: Place) -> Result<Content, CellError> {
    Calculator::new(cells).cell(place)
}

/// Works out a formula that is not in any cell. `formula` starts after the `=`.
pub fn formula(cells: &Cells, formula: &str) -> Result<Content, CellError> {
    Calculator::new(cells).formula(formula)
}

struct Calculator<'a> {
    cells: &'a Cells,
    /// `None` means we are still in the middle of working that cell out.
    known: HashMap<Place, Option<Result<Content, CellError>>>,
    depth: usize,
}

impl<'a> Calculator<'a> {
    fn new(cells: &'a Cells) -> Self {
        Self {
            cells,
            known: HashMap::new(),
            depth: 0,
        }
    }

    fn cell(&mut self, place: Place) -> Result<Content, CellError> {
        let cells = self.cells;
        let Some(typed) = cells.get(&place) else {
            return Ok(Content::Empty);
        };
        let Some(formula) = typed.strip_prefix('=') else {
            return Ok(match parse_number(typed) {
                Some(number) => Content::Number(number),
                None => Content::Text(typed.clone()),
            });
        };

        match self.known.get(&place) {
            Some(Some(result)) => return result.clone(),
            Some(None) => return Err(CellError::Circular),
            None => {}
        }
        self.known.insert(place, None);
        let result = self.formula(formula);
        self.known.insert(place, Some(result.clone()));
        result
    }

    fn formula(&mut self, formula: &str) -> Result<Content, CellError> {
        let mut rest = formula;
        let value = self.sum(&mut rest)?;
        if rest.trim_start().is_empty() {
            Ok(value)
        } else {
            Err(CellError::Name)
        }
    }

    fn sum(&mut self, rest: &mut &str) -> Result<Content, CellError> {
        let mut total = self.product(rest)?;
        loop {
            let sign = if take(rest, '+') {
                1.0
            } else if take(rest, '-') {
                -1.0
            } else {
                return Ok(total);
            };
            let next = self.product(rest)?;
            total = number(total.to_number()? + sign * next.to_number()?)?;
        }
    }

    fn product(&mut self, rest: &mut &str) -> Result<Content, CellError> {
        let mut total = self.factor(rest)?;
        loop {
            if take(rest, '*') {
                let next = self.factor(rest)?;
                total = number(total.to_number()? * next.to_number()?)?;
            } else if take(rest, '/') {
                let next = self.factor(rest)?.to_number()?;
                if next == 0.0 {
                    return Err(CellError::DivideByZero);
                }
                total = number(total.to_number()? / next)?;
            } else {
                return Ok(total);
            }
        }
    }

    /// Everything that can nest goes through here, so this is where depth is
    /// counted.
    fn factor(&mut self, rest: &mut &str) -> Result<Content, CellError> {
        if self.depth == MAX_DEPTH {
            return Err(CellError::TooDeep);
        }
        self.depth += 1;
        let result = self.factor_inside(rest);
        self.depth -= 1;
        result
    }

    fn factor_inside(&mut self, rest: &mut &str) -> Result<Content, CellError> {
        if take(rest, '-') {
            return number(-self.factor(rest)?.to_number()?);
        }
        if take(rest, '(') {
            let value = self.sum(rest)?;
            return expect(rest, ')').map(|()| value);
        }

        let word = take_word(rest);
        if let Some(place) = Place::parse(word) {
            return self.cell(place?);
        }
        if word.eq_ignore_ascii_case("SUM") {
            expect(rest, '(')?;
            return self.sum_function(rest);
        }
        if Kind::from_function(word).is_some() {
            expect(rest, '(')?;
            return self.label(take_until_closed(rest)?);
        }
        number(parse_number(word).ok_or(CellError::Name)?)
    }

    /// The value of a page element such as `BUTTON(Buy now)` is its label. If
    /// that happens to be a formula, it is worked out first, so `HEADING(A1)`
    /// shows what is in A1.
    fn label(&mut self, text: &str) -> Result<Content, CellError> {
        let text = text.trim();
        match self.formula(text) {
            // Not a formula, unless it is a cell that has this error in it.
            Err(CellError::Name) if Place::parse(text).is_none() => {
                Ok(Content::Text(text.to_string()))
            }
            result => result,
        }
    }

    /// `SUM`, from after its `(`. Text inside a range is skipped, as in Excel.
    fn sum_function(&mut self, rest: &mut &str) -> Result<Content, CellError> {
        let mut total = 0.0;
        loop {
            if let Some((from, to)) = take_range(rest) {
                let (from, to) = (from?, to?);
                let rows = from.row.min(to.row)..=from.row.max(to.row);
                let columns = from.column.min(to.column)..=from.column.max(to.column);
                // Only look at cells that have something in them, because the
                // whole sheet has 16 million.
                let cells = self.cells;
                for place in cells.keys() {
                    if rows.contains(&place.row)
                        && columns.contains(&place.column)
                        && let Content::Number(number) = self.cell(*place)?
                    {
                        total += number;
                    }
                }
            } else {
                total += self.sum(rest)?.to_number()?;
            }
            if !take(rest, ',') {
                expect(rest, ')')?;
                return number(total);
            }
        }
    }
}

fn number(number: f64) -> Result<Content, CellError> {
    if number.is_finite() {
        Ok(Content::Number(number))
    } else {
        Err(CellError::Number)
    }
}

/// Skips spaces, then `wanted` if it is next.
fn take(rest: &mut &str, wanted: char) -> bool {
    *rest = rest.trim_start();
    match rest.strip_prefix(wanted) {
        Some(after) => {
            *rest = after;
            true
        }
        None => false,
    }
}

fn expect(rest: &mut &str, wanted: char) -> Result<(), CellError> {
    if take(rest, wanted) {
        Ok(())
    } else {
        Err(CellError::Name)
    }
}

/// Skips spaces, then takes letters, digits and dots.
fn take_word<'a>(rest: &mut &'a str) -> &'a str {
    let text = rest.trim_start();
    let end = text
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .unwrap_or(text.len());
    let (word, after) = text.split_at(end);
    *rest = after;
    word
}

/// Takes everything up to the `)` that matches a `(` already taken.
fn take_until_closed<'a>(rest: &mut &'a str) -> Result<&'a str, CellError> {
    let mut open = 1;
    for (index, character) in rest.char_indices() {
        match character {
            '(' => open += 1,
            ')' => open -= 1,
            _ => {}
        }
        if open == 0 {
            let inside = &rest[..index];
            *rest = &rest[index + 1..];
            return Ok(inside);
        }
    }
    Err(CellError::Name)
}

/// Takes a range such as `A1:B9`, or nothing at all if there is not one here.
fn take_range(rest: &mut &str) -> Option<(Result<Place, CellError>, Result<Place, CellError>)> {
    let mut ahead = *rest;
    let from = Place::parse(take_word(&mut ahead))?;
    if !take(&mut ahead, ':') {
        return None;
    }
    let to = Place::parse(take_word(&mut ahead))?;
    *rest = ahead;
    Some((from, to))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Works out `text` with the given cells filled in.
    fn calculate(typed: &[(&str, &str)], text: &str) -> String {
        let cells = typed
            .iter()
            .map(|(name, typed)| (Place::parse(name).unwrap().unwrap(), typed.to_string()))
            .collect();
        match formula(&cells, text) {
            Ok(content) => content.to_string(),
            Err(error) => error.to_string(),
        }
    }

    #[test]
    fn arithmetic() {
        for (text, expected) in [
            ("1+2*3", "7"),
            ("(1 + 2) * 3", "9"),
            ("10-4-3", "3"),
            ("24/4/3", "2"),
            ("--2", "2"),
            ("2*-3", "-6"),
            ("1.5+1", "2.5"),
            ("0*-1", "0"),
        ] {
            assert_eq!(calculate(&[], text), expected, "{text}");
        }
    }

    #[test]
    fn cells() {
        let typed = [("A1", "2"), ("b2", "=A1*10"), ("AA3", "=B2+a1")];
        assert_eq!(calculate(&typed, "AA3"), "22");
        assert_eq!(calculate(&typed, "Z9+1"), "1", "an empty cell is 0");
        assert_eq!(calculate(&[("A1", "hello")], "A1"), "hello");
    }

    #[test]
    fn sum() {
        let typed = [("A1", "1"), ("A2", "2"), ("A3", "text"), ("B2", "=A2*10")];
        assert_eq!(calculate(&typed, "SUM(A1:A3)"), "3");
        assert_eq!(calculate(&typed, "sum(B3:A1)"), "23");
        assert_eq!(calculate(&typed, "SUM(A1:A2, B2, 4+1) * 2"), "56");
        assert_eq!(calculate(&typed, "SUM(A1:IV65536)"), "23");
    }

    #[test]
    fn errors() {
        let typed = [("A1", "text"), ("A2", "=1/0")];
        for (text, expected) in [
            ("", "#NAME?"),
            ("1+", "#NAME?"),
            ("(1", "#NAME?"),
            ("1 2", "#NAME?"),
            ("VLOOKUP(1)", "#NAME?"),
            ("inf", "#NAME?"),
            ("é", "#NAME?"),
            ("A1+1", "#VALUE!"),
            ("-A1", "#VALUE!"),
            ("A2+1", "#DIV/0!"),
            ("SUM(A1:A2)", "#DIV/0!"),
            ("A0", "#REF!"),
            ("A65537", "#REF!"),
            ("IW1", "#REF!"),
            ("SUM(A1:A99999999999999999999)", "#REF!"),
            ("ZZZZZZZZZZZZZZZZZZZZZZZZ1", "#REF!"),
        ] {
            assert_eq!(calculate(&typed, text), expected, "{text}");
        }
        let big = format!("1{}", "0".repeat(300));
        assert_eq!(calculate(&[], &format!("{big}*{big}")), "#NUM!");
    }

    #[test]
    fn page_elements_are_worth_their_labels() {
        let typed = [("A1", "Regret Shop"), ("A2", "=1/0"), ("A3", "=NOPE()")];
        for (text, expected) in [
            ("BUTTON(Buy now)", "Buy now"),
            ("heading( A1 )", "Regret Shop"),
            ("TEXT(2*21)", "42"),
            ("TEXT(Hello (world), 50% off)", "Hello (world), 50% off"),
            ("TEXT()", ""),
            ("TEXT(A2)", "#DIV/0!"),
            ("TEXT(A3)", "#NAME?"),
            ("BUTTON(Buy", "#NAME?"),
            ("BUTTON", "#NAME?"),
            ("BUTTON(a)+1", "#VALUE!"),
        ] {
            assert_eq!(calculate(&typed, text), expected, "{text}");
        }
    }

    #[test]
    fn circular_formulas_are_errors() {
        assert_eq!(calculate(&[("A1", "=A1")], "A1"), "#CIRC!");
        let typed = [("A1", "=B1+1"), ("B1", "=C1"), ("C1", "=SUM(A1:A9)")];
        assert_eq!(calculate(&typed, "B1"), "#CIRC!");
    }

    #[test]
    fn using_a_cell_twice_is_not_circular() {
        assert_eq!(calculate(&[("A1", "=B1"), ("B1", "3")], "A1+A1"), "6");
    }

    #[test]
    fn shared_cells_are_only_worked_out_once() {
        // Working each one out twice would take 2 to the power of 100 steps.
        let mut cells = Cells::new();
        for row in 0..100 {
            let next = row + 2;
            let place = Place { row, column: 0 };
            cells.insert(place, format!("=(A{next}+A{next})/2"));
        }
        cells.insert(
            Place {
                row: 100,
                column: 0,
            },
            "7".to_string(),
        );
        let first = cell(&cells, Place { row: 0, column: 0 });
        assert_eq!(first, Ok(Content::Number(7.0)));
    }

    #[test]
    fn deep_nesting_is_an_error_not_a_crash() {
        let brackets = format!("{}1{}", "(".repeat(100_000), ")".repeat(100_000));
        assert_eq!(calculate(&[], &brackets), "#CALC!");
        assert_eq!(
            calculate(&[], &format!("{}1", "-".repeat(100_000))),
            "#CALC!"
        );

        let mut cells = Cells::new();
        for row in 0..60_000 {
            cells.insert(Place { row, column: 0 }, format!("=A{}", row + 2));
        }
        let first = cell(&cells, Place { row: 0, column: 0 });
        assert_eq!(first, Err(CellError::TooDeep));
        // Long is fine, as long as it is not deep.
        let long = format!("{}1", "1+".repeat(10_000));
        assert_eq!(calculate(&[], &long), "10001");
    }
}
