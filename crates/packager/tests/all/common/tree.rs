//! Places built in code, for the tests of what the packager reads in one.

use std::fmt::Write as _;

/// An instance of a place: its class, its name, what it has in it and its properties.
pub struct Item {
    pub class: &'static str,
    pub name: &'static str,
    pub properties: String,
    pub children: Vec<Item>,
}

pub fn item(class: &'static str, name: &'static str, children: Vec<Item>) -> Item {
    Item {
        class,
        name,
        properties: String::new(),
        children,
    }
}

/// A script; the `Script` class unless it is a module.
pub fn script(class: &'static str, name: &'static str, source: &str) -> Item {
    let mut item = item(class, name, Vec::new());
    item.properties =
        format!("<ProtectedString name=\"Source\"><![CDATA[{source}]]></ProtectedString>");
    item
}

pub fn value(class: &'static str, name: &'static str, value: &str) -> Item {
    let kind = match class {
        "IntValue" => "int64",
        "NumberValue" => "double",
        _ => "string",
    };
    let mut item = item(class, name, Vec::new());
    item.properties = format!("<{kind} name=\"Value\">{value}</{kind}>");
    item
}

/// An instance with one attribute, a number or a text, as a place file keeps it.
pub fn with_attribute(mut item: Item, name: &str, number: Option<f64>, text: &str) -> Item {
    let mut bytes = 1u32.to_le_bytes().to_vec();
    let mut put = |text: &str| {
        bytes.extend((text.len() as u32).to_le_bytes());
        bytes.extend(text.as_bytes());
    };
    put(name);
    match number {
        Some(number) => {
            bytes.push(0x06);
            bytes.extend(number.to_le_bytes());
        }
        None => {
            bytes.push(0x02);
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text.as_bytes());
        }
    }
    let _ = write!(
        item.properties,
        "<BinaryString name=\"AttributesSerialize\">{}</BinaryString>",
        base64(&bytes)
    );
    item
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let bits = (0..3).fold(0u32, |bits, n| {
            bits << 8 | u32::from(three.get(n).copied().unwrap_or(0))
        });
        for n in 0..4 {
            let letter = LETTERS[(bits >> (18 - 6 * n) & 63) as usize] as char;
            out.push(if n <= three.len() { letter } else { '=' });
        }
    }
    out
}

fn write(item: &Item, count: &mut usize, out: &mut String) {
    *count += 1;
    let _ = write!(
        out,
        "<Item class=\"{}\" referent=\"R{count}\"><Properties><string name=\"Name\">{}</string>{}\
         </Properties>",
        item.class, item.name, item.properties
    );
    for child in &item.children {
        write(child, count, out);
    }
    out.push_str("</Item>");
}

/// The place file of these services.
pub fn place_text(services: &[Item]) -> String {
    let mut text = "<roblox version=\"4\">".to_owned();
    let mut count = 0;
    for service in services {
        write(service, &mut count, &mut text);
    }
    text.push_str("</roblox>");
    text
}
