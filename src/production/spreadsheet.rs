//! The database, which is a spreadsheet.
//!
//! `;` sends it one of three commands:
//!
//! ```text
//! B2: 42       store something in a cell
//! B2           read a cell
//! =A1+B2       work out a formula
//! ```
//!
//! If any cells are page elements, storing something also saves the page.
//!
//! It is saved as a CSV file with the formulas still in it, so Excel can open it
//! and do its own damage.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, fchown};
use std::path::{Path, PathBuf};
use std::process;

use super::formula::{self, CellError, Cells, Content, Place, parse_number};
use super::page::{self, Element, Kind};

/// What every production database is eventually called.
pub const FILE_NAME: &str = "database_FINAL_v2.csv";

/// The person who always has it open.
pub const LOCKED_BY: &str = "STEVE";

/// Saved after the last row. Files without it are somebody else's, and are never
/// overwritten. It is not on the first row because that would move every other
/// row down, and break the formulas in Excel.
const MARKER: &str = "Made by Regret. Do not delete this row.";

pub struct Spreadsheet {
    path: PathBuf,
    cells: Cells,
    /// Whether the file has been seen or saved, so should still be there.
    has_file: bool,
}

impl Spreadsheet {
    /// Loads the file, or starts an empty spreadsheet if there is none.
    pub fn open(path: &Path) -> Result<Self, String> {
        let cells = read(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            has_file: cells.is_some(),
            cells: cells.unwrap_or_default(),
        })
    }

    /// Picks up what anything else has saved, so that storing does not undo it.
    fn reload(&mut self) -> Result<(), String> {
        match read(&self.path)? {
            Some(cells) => self.cells = cells,
            None if self.has_file => {
                return Err(format!(
                    "will not save {}: it has disappeared",
                    self.path.display()
                ));
            }
            None => {}
        }
        Ok(())
    }

    /// Runs a command and returns the answer. Bad commands and formulas give
    /// answers such as `#NAME?`; only failing to save is an error.
    ///
    /// Text is not escaped in any way, so if part of a command came from a user
    /// and starts with `=`, it is a formula.
    pub fn command(&mut self, command: &str, locked: bool) -> Result<String, String> {
        let command = command.trim();
        if let Some(formula) = command.strip_prefix('=') {
            return Ok(show(formula::formula(&self.cells, formula)));
        }

        let (name, typed) = match command.split_once(':') {
            Some((name, typed)) => (name.trim_end(), Some(typed.trim())),
            None => (command, None),
        };
        let place = match Place::parse(name) {
            Some(Ok(place)) => place,
            Some(Err(error)) => return Ok(error.to_string()),
            None => return Ok(CellError::Name.to_string()),
        };

        if let Some(typed) = typed {
            if locked {
                return Ok(format!("{FILE_NAME} is locked for editing by {LOCKED_BY}"));
            }
            // shortcut: a save between here and ours is lost, lock the file if that matters.
            self.reload()?;
            let typed = autocorrect(typed);
            if typed.is_empty() {
                self.cells.remove(&place);
            } else {
                self.cells.insert(place, typed);
            }
            save(&self.path, &write_file(&self.cells))?;
            self.has_file = true;
            self.save_page()?;
        }
        Ok(show(formula::cell(&self.cells, place)))
    }

    fn save_page(&self) -> Result<(), String> {
        let elements: Vec<Element> = self
            .cells
            .iter()
            .filter_map(|(place, typed)| {
                Some(Element {
                    kind: Kind::from_typed(typed)?,
                    place: *place,
                    label: show(formula::cell(&self.cells, *place)),
                })
            })
            .collect();

        let path = self.path.with_file_name(page::FILE_NAME);
        match fs::read(&path) {
            Ok(old) if old.starts_with(page::MARKER.as_bytes()) => {}
            // Most programs have no page, and should not be given one.
            _ if elements.is_empty() => return Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Ok(_) => {
                return Err(format!(
                    "will not replace {}: Regret did not make it",
                    path.display()
                ));
            }
            Err(error) => return Err(format!("could not read {}: {error}", path.display())),
        }
        save(&path, &page::render(&elements))
    }
}

/// Reads the file, or gives `None` if there is none.
fn read(path: &Path) -> Result<Option<Cells>, String> {
    match fs::read_to_string(path) {
        Ok(text) => parse_file(&text)
            .map(Some)
            .map_err(|problem| format!("will not use {}: {problem}", path.display())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("could not read {}: {error}", path.display())),
    }
}

fn save(path: &Path, text: &str) -> Result<(), String> {
    replace(path, text).map_err(|error| format!("could not save {}: {error}", path.display()))
}

/// Writes a new file, then renames it over the old one, so that failing leaves
/// the old one as it was.
fn replace(path: &Path, text: &str) -> io::Result<()> {
    // Renaming over a symlink would replace the link and not the file.
    let path = match fs::canonicalize(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return fs::write(path, text),
        result => result?,
    };
    // Renaming works even on a read-only file, so check that it can be written.
    let old = OpenOptions::new().write(true).open(&path)?;
    let permissions = old.metadata()?.permissions();

    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}.tmp", process::id()));
    let temporary = path.with_file_name(name);
    let new = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let write = || {
        // Group and permissions before any data. Access lists are not kept, and
        // one inherited from the folder can still let others read the new file.
        #[cfg(unix)]
        fchown(&new, None, Some(old.metadata()?.gid()))?;
        new.set_permissions(permissions)?;
        (&new).write_all(text.as_bytes())?;
        new.sync_all()?;
        fs::rename(&temporary, &path)
    };
    let result = write();
    if result.is_err() {
        // The first error is the one worth reporting.
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn show(result: Result<Content, CellError>) -> String {
    match result {
        Ok(content) => content.to_string(),
        Err(error) => error.to_string(),
    }
}

/// Improves what somebody typed, whether or not they wanted that.
fn autocorrect(typed: &str) -> String {
    if typed.starts_with('=') {
        return typed.to_string();
    }
    if let Some(number) = parse_number(typed) {
        return Content::Number(number).to_string();
    }
    as_date(typed).unwrap_or_else(|| typed.to_string())
}

const MONTHS: [(&str, u32); 12] = [
    ("January", 31),
    ("February", 29),
    ("March", 31),
    ("April", 30),
    ("May", 31),
    ("June", 30),
    ("July", 31),
    ("August", 31),
    ("September", 30),
    ("October", 31),
    ("November", 30),
    ("December", 31),
];

/// Finds a date in things that are not dates, such as the gene `MARCH1`, the
/// score `3-2` and the fraction `1/2`. Day first, because this is not America.
fn as_date(typed: &str) -> Option<String> {
    let (day, month) = if let Some((day, month)) = typed.split_once(['/', '-'])
        && let (Ok(day), Ok(month)) = (day.parse(), month.parse::<usize>())
    {
        (day, month.checked_sub(1)?)
    } else {
        let digits = typed.find(|c: char| c.is_ascii_digit())?;
        let (name, day) = typed.split_at(digits);
        let name = name.trim_end_matches([' ', '-']).to_ascii_lowercase();
        // Any abbreviation of three letters or more, including `sept`.
        let month = MONTHS
            .iter()
            .position(|(month, _)| month.to_ascii_lowercase().starts_with(&name))
            .filter(|_| name.len() >= 3)?;
        (day.parse().ok()?, month)
    };
    let (name, days) = MONTHS.get(month)?;
    (1..=*days)
        .contains(&day)
        .then(|| format!("{day}-{}", &name[..3]))
}

fn write_file(cells: &Cells) -> String {
    let mut text = String::new();
    let mut at = Place { row: 0, column: 0 };
    // Cells are in order, so this only ever moves right and down.
    for (place, typed) in cells {
        while at.row < place.row {
            text.push('\n');
            at = Place {
                row: at.row + 1,
                column: 0,
            };
        }
        while at.column < place.column {
            text.push(',');
            at.column += 1;
        }
        if typed.contains([',', '"', '\n', '\r']) {
            text += &format!("\"{}\"", typed.replace('"', "\"\""));
        } else {
            text += typed;
        }
    }
    text += "\n\n";
    text += MARKER;
    text.push('\n');
    text
}

/// Reads a file back, refusing anything that saving would later destroy.
fn parse_file(text: &str) -> Result<Cells, String> {
    let mut cells = Cells::new();
    // Excel puts an invisible mark at the start of some files.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = parse_csv(text);
    let is_blank = |row: &Vec<String>| row.iter().all(String::is_empty);
    while rows.last().is_some_and(is_blank) {
        rows.pop();
    }
    // Only the last row counts, in case somebody stores the same text in a cell.
    let Some(last) = rows.pop().filter(|row| row[0] == MARKER) else {
        return Err("Regret did not make it, or its last row is missing".to_string());
    };
    // Excel adds empty ones, which are fine to lose.
    if last[1..].iter().any(|field| !field.is_empty()) {
        return Err(format!("there are cells beside `{MARKER}`"));
    }

    for (row, fields) in rows.into_iter().enumerate() {
        for (column, field) in fields.into_iter().enumerate() {
            if !field.is_empty() {
                let place = Place::new(row, column).ok_or("it is too big")?;
                cells.insert(place, field);
            }
        }
    }
    Ok(cells)
}

/// Splits CSV into rows of fields. Quoted fields may contain anything, with
/// quotes doubled.
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = vec![vec![String::new()]];
    let mut quoted = false;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        let row = rows.last_mut().expect("there is always a row");
        let field = row.last_mut().expect("there is always a field");
        match character {
            '"' if quoted && characters.peek() == Some(&'"') => {
                characters.next();
                field.push('"');
            }
            '"' if quoted => quoted = false,
            _ if quoted => field.push(character),
            '"' if field.is_empty() => quoted = true,
            ',' => row.push(String::new()),
            '\r' if characters.peek() == Some(&'\n') => {}
            '\n' => rows.push(vec![String::new()]),
            _ => field.push(character),
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A path in a fresh directory, so tests can run at the same time.
    fn fresh_path(name: &str) -> PathBuf {
        let directory = std::env::temp_dir()
            .join(format!("regret-{}", std::process::id()))
            .join(name);
        fs::create_dir_all(&directory).unwrap();
        directory.join(FILE_NAME)
    }

    #[test]
    fn stores_reads_and_calculates() {
        let mut sheet = Spreadsheet::open(&fresh_path("stores")).unwrap();
        let mut run = |command| sheet.command(command, false).unwrap();
        assert_eq!(run("A1: 40"), "40");
        assert_eq!(run("a2 : =A1+2"), "42", "storing gives the result");
        assert_eq!(run("A2"), "42");
        assert_eq!(run("=A2*2"), "84");
        assert_eq!(run("B9"), "");
        assert_eq!(run("A1:"), "", "storing nothing clears the cell");
        assert_eq!(run("A2"), "2");
        assert_eq!(run("SELECT * FROM users"), "#NAME?");
        assert_eq!(run("A0: 1"), "#REF!");
        assert_eq!(run(""), "#NAME?");
    }

    #[test]
    fn autocorrects() {
        for (typed, expected) in [
            ("MARCH1", "1-Mar"),
            ("SEPT2", "2-Sep"),
            ("Dec-25", "25-Dec"),
            ("1/2", "1-Feb"),
            ("3-2", "3-Feb"),
            ("007", "7"),
            ("1.50", "1.5"),
            ("2310009E13", "23100090000000000000"),
        ] {
            assert_eq!(autocorrect(typed), expected, "{typed}");
        }
        for typed in [
            "hello", "MARCH32", "MA1", "13/13", "0/1", "1/0", "1/2/3", "=1/2", "é1",
        ] {
            assert_eq!(autocorrect(typed), typed);
        }
    }

    #[test]
    fn survives_being_closed_and_opened() {
        let path = fresh_path("survives");
        let awkward = "commas, \"quotes\"\nand lines";
        let mut sheet = Spreadsheet::open(&path).unwrap();
        for command in [&format!("C3: {awkward}"), "A1: MARCH1", "B5: =1+1"] {
            sheet.command(command, false).unwrap();
        }
        let mut reopened = Spreadsheet::open(&path).unwrap();
        assert_eq!(reopened.cells, sheet.cells);
        assert_eq!(reopened.command("C3", false).unwrap(), awkward);
        assert_eq!(reopened.command("A1", false).unwrap(), "1-Mar");
    }

    #[test]
    fn file_has_every_cell_where_excel_expects_it() {
        let mut cells = Cells::new();
        for (name, typed) in [("B1", "x"), ("A3", "=B1")] {
            cells.insert(Place::parse(name).unwrap().unwrap(), typed.to_string());
        }
        assert_eq!(write_file(&cells), format!(",x\n\n=B1\n\n{MARKER}\n"));
    }

    #[test]
    fn reads_files_that_excel_has_saved() {
        let text = format!("\u{feff}1,\"a,b\"\r\n,\r\n{MARKER},\r\n");
        let cells = parse_file(&text).unwrap();
        let fields: Vec<_> = cells.values().collect();
        assert_eq!(fields, ["1", "a,b"]);
    }

    #[test]
    fn storing_the_marker_does_not_lose_anything() {
        let mut cells = Cells::new();
        for name in ["A1", "B1", "A2"] {
            cells.insert(Place::parse(name).unwrap().unwrap(), MARKER.to_string());
        }
        assert_eq!(parse_file(&write_file(&cells)), Ok(cells));
    }

    #[test]
    fn never_touches_a_file_it_did_not_make() {
        for (name, contents) in [("theirs", "my,real,data\n"), ("empty", "")] {
            let path = fresh_path(name);
            fs::write(&path, contents).unwrap();
            assert!(Spreadsheet::open(&path).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), contents);
        }
    }

    #[test]
    fn overlapping_runs_keep_each_others_cells() {
        let path = fresh_path("overlapping");
        let mut first = Spreadsheet::open(&path).unwrap();
        let mut second = Spreadsheet::open(&path).unwrap();
        second.command("B1: 2", false).unwrap();
        first.command("A1: 1", false).unwrap();
        second.command("C1: =A1+B1", false).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("1,2,=A1+B1\n\n{MARKER}\n")
        );
    }

    #[test]
    fn never_replaces_a_file_that_appeared_after_opening() {
        for stored_before in [false, true] {
            let path = fresh_path(&format!("appeared_{stored_before}"));
            let mut sheet = Spreadsheet::open(&path).unwrap();
            if stored_before {
                sheet.command("A1: 1", false).unwrap();
            }
            fs::write(&path, "real,data\n").unwrap();
            assert!(sheet.command("A1: mine", false).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), "real,data\n");
        }
    }

    #[test]
    fn refuses_to_store_if_its_file_has_disappeared() {
        let path = fresh_path("disappeared");
        let mut made_it = Spreadsheet::open(&path).unwrap();
        made_it.command("A1: 1", false).unwrap();
        // Clearing the only cell still leaves a file.
        made_it.command("A1:", false).unwrap();
        let mut found_it = Spreadsheet::open(&path).unwrap();
        fs::remove_file(&path).unwrap();
        for sheet in [&mut made_it, &mut found_it] {
            let error = sheet.command("B1: 2", false).unwrap_err();
            assert!(error.contains("disappeared"), "{error}");
            assert!(!path.exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn saving_keeps_permissions_and_symlinks() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let link = fresh_path("symlink");
        let target = fresh_path("symlink_target").with_file_name("target.csv");
        symlink(&target, &link).unwrap();
        let mut sheet = Spreadsheet::open(&link).unwrap();
        sheet.command("A1: 1", false).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
        sheet.command("A1: 2", false).unwrap();

        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert!(fs::read_to_string(&target).unwrap().starts_with("2\n"));
        let mode = fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn saving_keeps_the_group() {
        use std::os::unix::fs::chown;
        let path = fresh_path("group");
        let mut sheet = Spreadsheet::open(&path).unwrap();
        sheet.command("A1: 1", false).unwrap();
        let group = || fs::metadata(&path).unwrap().gid();
        let usual = group();
        let ours = process::Command::new("id").arg("-G").output().unwrap();
        let ours = String::from_utf8(ours.stdout).unwrap();
        let mut others = ours.split_whitespace().map(|id| id.parse().unwrap());
        let Some(other) = others.find(|id| *id != usual) else {
            eprintln!("skipped: this user is only in one group");
            return;
        };
        chown(&path, None, Some(other)).unwrap();
        sheet.command("A1: 2", false).unwrap();
        assert_eq!(group(), other);
    }

    #[test]
    fn refuses_to_save_over_a_read_only_file() {
        let path = fresh_path("read_only");
        let mut sheet = Spreadsheet::open(&path).unwrap();
        sheet.command("A1: 1", false).unwrap();
        let before = fs::read_to_string(&path).unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        assert!(sheet.command("A1: 2", false).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }

    #[test]
    fn refuses_a_file_with_cells_beside_the_marker() {
        let path = fresh_path("beside_marker");
        let before = format!("1\n\n{MARKER},,my total,99\n");
        fs::write(&path, &before).unwrap();
        let result = Spreadsheet::open(&path).and_then(|mut sheet| sheet.command("A1: 2", false));
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        assert!(result.unwrap_err().contains("beside"));
    }

    #[test]
    fn refuses_a_file_that_is_not_utf_8() {
        let path = fresh_path("not_utf_8");
        // Regret's own file, after something saved it as Latin-1.
        let before = [b"caf\xe9\n\n", MARKER.as_bytes(), b"\n"].concat();
        fs::write(&path, &before).unwrap();
        let result = Spreadsheet::open(&path).and_then(|mut sheet| sheet.command("B1: 2", false));
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(result.is_err());
    }

    #[test]
    fn refuses_a_file_too_big_to_save_again() {
        let text = format!("{}x\n{MARKER}\n", "\n".repeat(65_536));
        assert_eq!(parse_file(&text), Err("it is too big".to_string()));
    }

    #[test]
    fn page_elements_make_a_page_that_stays_up_to_date() {
        let path = fresh_path("page");
        let page = || fs::read_to_string(path.with_file_name(page::FILE_NAME));
        let mut sheet = Spreadsheet::open(&path).unwrap();
        let mut run = |command| sheet.command(command, false).unwrap();

        run("A1: secret");
        assert!(page().is_err(), "no elements, so no page");
        assert_eq!(run("B2: =HEADING(A2)"), "");
        run("A2: Welcome");
        let text = page().unwrap();
        assert!(
            text.contains(r#"<h1 style="grid-area: 2 / 2">Welcome</h1>"#),
            "{text}"
        );
        assert!(!text.contains("secret"), "other cells are private");
        run("B2:");
        assert!(!page().unwrap().contains("<h1"), "removed again");
    }

    #[test]
    fn never_replaces_a_page_it_did_not_make() {
        let path = fresh_path("their_page");
        let page = path.with_file_name(page::FILE_NAME);
        fs::write(&page, "<!DOCTYPE html>\nmine").unwrap();
        let mut sheet = Spreadsheet::open(&path).unwrap();
        assert!(sheet.command("A1: 1", false).is_ok(), "no page needed");
        assert!(sheet.command("A1: =TEXT(hi)", false).is_err());
        assert_eq!(fs::read_to_string(&page).unwrap(), "<!DOCTYPE html>\nmine");
    }

    #[test]
    fn reading_does_not_create_a_file() {
        let path = fresh_path("reading");
        Spreadsheet::open(&path)
            .unwrap()
            .command("=1+1", false)
            .unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn a_locked_spreadsheet_can_only_be_read() {
        let mut sheet = Spreadsheet::open(&fresh_path("locked")).unwrap();
        sheet.command("A1: 1", false).unwrap();
        assert_eq!(
            sheet.command("A1: 2", true).unwrap(),
            "database_FINAL_v2.csv is locked for editing by STEVE"
        );
        assert_eq!(sheet.command("A1", true).unwrap(), "1");
    }
}
