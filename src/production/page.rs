//! The frontend, which is the spreadsheet with some of its cells drawn.
//!
//! A cell holding `=HEADING(...)`, `=TEXT(...)`, `=INPUT(...)` or `=BUTTON(...)`
//! goes on a web page, in the same place on a grid as it has in the spreadsheet.
//! Moving a button means moving it to another cell. Other cells stay private.
//!
//! There is no server for buttons to talk to, so they write an email instead.
//! It is a valid Regret comment.

use super::formula::Place;

/// Saved next to the spreadsheet.
pub const FILE_NAME: &str = "index_FINAL_v2.html";

/// How the file starts. Files that do not are somebody else's, and are never
/// overwritten.
pub const MARKER: &str = "<!DOCTYPE html>\n<!-- Made by Regret. -->\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Heading,
    Text,
    Input,
    Button,
}

impl Kind {
    /// Finds the kind that a formula function makes, if it makes one.
    pub fn from_function(name: &str) -> Option<Self> {
        match name.to_ascii_uppercase().as_str() {
            "HEADING" => Some(Self::Heading),
            "TEXT" => Some(Self::Text),
            "INPUT" => Some(Self::Input),
            "BUTTON" => Some(Self::Button),
            _ => None,
        }
    }

    /// Finds the kind of element that a cell is, from what was typed into it.
    pub fn from_typed(typed: &str) -> Option<Self> {
        let (name, _) = typed.strip_prefix('=')?.split_once('(')?;
        Self::from_function(name.trim())
    }
}

pub struct Element {
    pub kind: Kind,
    pub place: Place,
    pub label: String,
}

/// Writes the whole page.
pub fn render(elements: &[Element]) -> String {
    let title = elements
        .iter()
        .find(|element| element.kind == Kind::Heading)
        .map_or("Regret", |element| &element.label);
    let title = escape(title);
    let body: String = elements.iter().map(render_element).collect();
    format!(
        r#"{MARKER}<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<title>{title}</title>
<style>{STYLE}</style>
<main>
{body}</main>
<script>{SCRIPT}</script>
</html>
"#
    )
}

fn render_element(element: &Element) -> String {
    let label = escape(&element.label);
    // Grid lines count from 1.
    let (row, column) = (element.place.row + 1, element.place.column + 1);
    let position = format!(r#"style="grid-area: {row} / {column}""#);
    match element.kind {
        Kind::Heading => format!("<h1 {position}>{label}</h1>\n"),
        Kind::Text => format!("<p {position}>{label}</p>\n"),
        Kind::Input => format!("<label {position}><span>{label}</span><input></label>\n"),
        Kind::Button => format!("<a {position} href=\"mailto:\" role=\"button\">{label}</a>\n"),
    }
}

/// The only thing in production mode that is escaped. The page runs in
/// somebody's browser, and they did not agree to any of this.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const STYLE: &str = "
  :root { color-scheme: light dark; font: 16px/1.5 system-ui, sans-serif; }
  body { margin: 0; overflow-x: auto; }
  main {
    display: grid;
    /* Scroll sideways when there is no room, as a spreadsheet does. */
    width: max-content;
    grid-auto-columns: minmax(4rem, max-content);
    grid-auto-rows: minmax(2.5rem, auto);
    gap: 0.5rem 1rem;
    align-items: end;
    padding: 1rem;
  }
  h1, p { margin: 0; max-width: 40ch; }
  h1 { font-size: 2rem; line-height: 1.2; }
  label span { display: block; margin-bottom: 0.3rem; font-size: 0.875rem; }
  input { font: inherit; padding: 0.4rem 0.6rem; box-sizing: border-box; width: 100%; }
  a {
    padding: 0.5rem 1rem;
    border-radius: 0.4rem;
    background: #1d4ed8;
    color: #fff;
    text-align: center;
    text-decoration: none;
  }
  a:hover { background: #1e40af; }
  a:focus-visible, input:focus-visible { outline: 3px solid #f59e0b; outline-offset: 2px; }
";

/// Turns each press into an email that would pass review: one more `RE:` every
/// time, the right word count, and never the same person twice in a row.
const SCRIPT: &str = r#"
  let sent = 0;
  for (const button of document.querySelectorAll("a")) {
    button.addEventListener("click", () => {
      const fields = [...document.querySelectorAll("label")].map(
        (label) => `${label.textContent}: ${label.querySelector("input").value}.`);
      const text = [`I pressed ${button.textContent}.`, ...fields].join(" ");
      const count = text.split(/\s+/).filter(Boolean).length;
      const from = sent % 2 ? "YOUR CUSTOMER'S MANAGER" : "YOUR CUSTOMER";
      const email = "RE: ".repeat(sent) +
        `PER MY LAST EMAIL ${text} KIND REGARDS, ${from} (${count} WORDS)`;
      button.href = `mailto:?subject=${encodeURIComponent(button.textContent)}` +
        `&body=${encodeURIComponent(email)}`;
      sent += 1;
    });
  }
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn element(kind: Kind, row: u32, column: u32, label: &str) -> Element {
        Element {
            kind,
            place: Place { row, column },
            label: label.to_string(),
        }
    }

    #[test]
    fn finds_elements_by_what_was_typed() {
        assert_eq!(Kind::from_typed("=BUTTON(Buy)"), Some(Kind::Button));
        assert_eq!(Kind::from_typed("= heading (A1)"), Some(Kind::Heading));
        for typed in ["BUTTON(Buy)", "=SUM(A1:A2)", "=BUTTON", "", "=1+1"] {
            assert_eq!(Kind::from_typed(typed), None, "{typed}");
        }
    }

    #[test]
    fn cells_become_grid_positions() {
        // C4 is the fourth row and the third column.
        let page = render(&[element(Kind::Button, 3, 2, "Buy now")]);
        assert!(page.starts_with(MARKER));
        assert!(page.contains(r#"<a style="grid-area: 4 / 3""#), "{page}");
        assert!(page.contains(">Buy now</a>"), "{page}");
    }

    #[test]
    fn the_first_heading_is_the_title() {
        let page = render(&[
            element(Kind::Text, 0, 0, "text"),
            element(Kind::Heading, 1, 0, "Shop"),
        ]);
        assert!(page.contains("<title>Shop</title>"), "{page}");
        assert!(render(&[]).contains("<title>Regret</title>"));
    }

    #[test]
    fn labels_cannot_add_html() {
        let page = render(&[element(Kind::Heading, 0, 0, "<img src=\"x\"> & co")]);
        assert!(!page.contains("<img"), "{page}");
        assert!(page.contains("&lt;img src=&quot;x&quot;&gt; &amp; co"));
    }
}
