//! The game's translations: the CSV file a developer exports from the site's
//! localisation page, put in each place as a `LocalizationTable` that every other table
//! comes before, as the site's own table does.

use std::path::Path;

use placewright_core::{DataModel, Value};

const SERVICE: &str = "LocalizationService";

/// What the table is called in a place.
pub const NAME: &str = "Translations";

/// The columns that are not a language's, and the field of an entry each is.
const COLUMNS: [(&str, &str); 4] = [
    ("Key", "key"),
    ("Context", "context"),
    ("Example", "examples"),
    ("Source", "source"),
];

/// Reads the file at `path` into what a table's `Contents` holds.
pub fn read(path: &Path) -> Result<String, String> {
    let wrong = |why: String| format!("the translations `{}` {why}", path.display());
    let bytes = std::fs::read(path).map_err(|why| wrong(format!("cannot be read: {why}")))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| wrong("are not UTF-8 text. Save them as CSV in UTF-8".to_owned()))?;
    contents(&text).map_err(wrong)
}

/// What a table's `Contents` holds for the text of a CSV file.
pub fn contents(text: &str) -> Result<String, String> {
    let mut rows = rows(text.trim_start_matches('\u{feff}'))?.into_iter();
    let head = rows.next().unwrap_or_default();
    let names: Vec<&str> = head.iter().map(|name| name.trim()).collect();
    let is = |name: &str, column: &str| name.eq_ignore_ascii_case(column);
    if !names.iter().any(|n| is(n, "Key") || is(n, "Source")) {
        return Err(
            "have no column named Key or Source in their first line. Give the CSV file the \
             localisation page exports"
                .to_owned(),
        );
    }
    let quoted = |text: &str| serde_json::Value::from(text).to_string();
    let mut entries = Vec::new();
    for row in rows {
        let mut fields = Vec::new();
        let mut values = Vec::new();
        for (name, cell) in names.iter().zip(&row) {
            if cell.is_empty() || name.is_empty() {
                continue;
            }
            match COLUMNS.iter().find(|(column, _)| is(name, column)) {
                Some((_, field)) => fields.push(format!("\"{field}\":{}", quoted(cell))),
                None => {
                    let locale = name.to_ascii_lowercase().replace('_', "-");
                    values.push(format!("{}:{}", quoted(&locale), quoted(cell)));
                }
            }
        }
        let is_named =
            |field: &String| field.starts_with("\"key\"") || field.starts_with("\"source\"");
        // A line of no text at all, as at the end of a sheet, is no entry.
        if !fields.iter().any(is_named) {
            continue;
        }
        fields.push(format!("\"values\":{{{}}}", values.join(",")));
        entries.push(format!("{{{}}}", fields.join(",")));
    }
    Ok(format!("[{}]", entries.join(",")))
}

/// Puts the table in a place, after those it has.
pub fn add(model: &mut DataModel, contents: &str) -> Result<(), String> {
    let mut put = || {
        let service = model.create_service(SERVICE)?;
        let table = model.create("LocalizationTable")?;
        model.set(table, "Name", Value::string(NAME))?;
        model.set_unchecked(table, "Contents", Value::string(contents))?;
        model.set_parent(table, Some(service))
    };
    put().map_err(|why: placewright_core::Error| {
        format!("cannot put the translations in the place: {why}")
    })
}

/// The cells of each line of a CSV file. A cell in quotes may hold commas, line breaks
/// and, doubled, quotes.
fn rows(text: &str) -> Result<Vec<Vec<String>>, String> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut letters = text.chars().peekable();
    let mut quoted = false;
    let mut line = 1;
    let mut opened = 0;
    while let Some(letter) = letters.next() {
        if letter == '\n' {
            line += 1;
        }
        match letter {
            '"' if quoted && letters.peek() == Some(&'"') => {
                letters.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            _ if quoted => cell.push(letter),
            '"' if cell.is_empty() => {
                quoted = true;
                opened = line;
            }
            ',' => row.push(std::mem::take(&mut cell)),
            '\r' if letters.peek() == Some(&'\n') => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            _ => cell.push(letter),
        }
    }
    if quoted {
        return Err(format!(
            "have a quote on line {opened} that is never closed"
        ));
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_becomes_a_tables_contents() {
        let sheet = "\u{feff}Key,Context,Example,Source,de,ES_mx\r\n\
                     Hi,,a sign,\"Hello, \"\"you\"\"\",Hallo,\r\n\
                     ,Shop.Door,,Open,\"Auf\nmachen\",Abrir\r\n\
                     ,,,,,\r\n";
        assert_eq!(
            contents(sheet).as_deref(),
            Ok(concat!(
                r#"[{"key":"Hi","examples":"a sign","source":"Hello, \"you\"","#,
                r#""values":{"de":"Hallo"}},"#,
                r#"{"context":"Shop.Door","source":"Open","#,
                r#""values":{"de":"Auf\nmachen","es-mx":"Abrir"}}]"#
            ))
        );
        assert_eq!(contents("Key,de").as_deref(), Ok("[]"));
        assert!(contents("a,b\n1,2").unwrap_err().contains("no column"));
        assert!(contents("Key\n\"x").unwrap_err().contains("line 2"));
    }
}
