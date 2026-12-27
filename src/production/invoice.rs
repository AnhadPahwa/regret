//! The bill for `^`. Nobody has to pay it.

use crate::interpreter::TAPE_LEN;

const CENTS_PER_CELL: u64 = 2;

/// The invoice for scaling up for the `number`th time.
pub fn invoice(number: u64) -> String {
    let cells = TAPE_LEN as u64;
    // The original tape was only free until you needed a second one.
    let dollars = (number + 1) * cells * CENTS_PER_CELL / 100;
    format!(
        "INVOICE #{number}: {} cells @ $0.{CENTS_PER_CELL:02}/month. Your tape now costs ${}/month.",
        with_commas(cells),
        with_commas(dollars),
    )
}

/// Writes a number with a comma between each group of three digits.
fn with_commas(number: u64) -> String {
    let digits = number.to_string();
    let mut result = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            result.push(',');
        }
        result.push(digit);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bill_grows_with_the_tape() {
        assert_eq!(
            invoice(1),
            "INVOICE #1: 30,000 cells @ $0.02/month. Your tape now costs $1,200/month."
        );
        assert_eq!(
            invoice(3),
            "INVOICE #3: 30,000 cells @ $0.02/month. Your tape now costs $2,400/month."
        );
    }

    #[test]
    fn commas() {
        assert_eq!(with_commas(0), "0");
        assert_eq!(with_commas(999), "999");
        assert_eq!(with_commas(1000), "1,000");
        assert_eq!(with_commas(1234567), "1,234,567");
    }
}
