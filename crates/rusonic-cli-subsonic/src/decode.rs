//! Response bodies: JSON or XML into one `Value` shape, and the Subsonic envelope.

use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use rusonic_cli_domain::{Reason, SourceError};
use serde_json::{Map, Value};

/// Parses a body and returns the content of a successful `subsonic-response`.
pub(crate) fn envelope(body: &[u8]) -> Result<Value, SourceError> {
    let text = String::from_utf8_lossy(body);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let mut root = match text.bytes().next() {
        Some(b'{') => serde_json::from_str(text).map_err(|_| decode(Reason::InvalidJson))?,
        Some(b'<') if is_html(text) => return Err(SourceError::Unsupported),
        Some(b'<') => xml_to_value(text)?,
        _ => return Err(decode(Reason::NeitherJsonNorXml)),
    };
    let response = root
        .get_mut("subsonic-response")
        .map(Value::take)
        .ok_or_else(|| decode(Reason::MissingResponse))?;
    match response.get("status").and_then(Value::as_str) {
        Some("ok") => Ok(response),
        Some("failed") => Err(failure(&response)),
        _ => Err(decode(Reason::UnknownStatus)),
    }
}

fn failure(response: &Value) -> SourceError {
    let error = crate::map::child(response, "error");
    let code = crate::map::number(error, "code").map_or(0, |c| i32::try_from(c).unwrap_or(0));
    match code {
        40 => SourceError::Auth,
        70 => SourceError::NotFound,
        _ => SourceError::Server {
            code,
            message: crate::map::string(error, "message")
                .unwrap_or_default()
                .into(),
        },
    }
}

fn is_html(text: &str) -> bool {
    let head: String = text
        .chars()
        .take(14)
        .collect::<String>()
        .to_ascii_lowercase();
    head.starts_with("<!doctype html") || head.starts_with("<html")
}

fn decode(reason: Reason) -> SourceError {
    SourceError::Decode(reason)
}

/// One element being built.
#[derive(Default)]
struct Node {
    name: String,
    fields: Map<String, Value>,
    text: String,
    has_children: bool,
}

impl Node {
    fn open(element: &BytesStart<'_>) -> Result<Self, SourceError> {
        let mut node = Node {
            name: element.name().as_ref().to_owned(),
            ..Node::default()
        };
        for attribute in element.attributes() {
            let attribute = attribute.map_err(|_| decode(Reason::InvalidXmlAttribute))?;
            let value = attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(|_| decode(Reason::InvalidXmlAttribute))?;
            node.fields.insert(
                attribute.key.as_ref().to_owned(),
                Value::String(value.into_owned()),
            );
        }
        Ok(node)
    }

    fn attach(&mut self, mut child: Node) {
        if !child.has_children && !child.text.trim().is_empty() {
            child
                .fields
                .insert("value".to_owned(), Value::String(child.text));
        }
        self.has_children = true;
        let slot = self
            .fields
            .entry(child.name)
            .or_insert_with(|| Value::Array(Vec::new()));
        // An attribute with the same name as a child element gives way to the element.
        if !slot.is_array() {
            *slot = Value::Array(Vec::new());
        }
        if let Value::Array(items) = slot {
            items.push(Value::Object(child.fields));
        }
    }
}

fn xml_to_value(text: &str) -> Result<Value, SourceError> {
    let mut reader = Reader::from_str(text);
    let mut stack: Vec<Node> = Vec::new();
    loop {
        let event = reader
            .read_event()
            .map_err(|_| decode(Reason::InvalidXml))?;
        let closed = match event {
            Event::Start(element) => {
                stack.push(Node::open(&element)?);
                None
            }
            Event::Empty(element) => Some(Node::open(&element)?),
            Event::End(_) => stack.pop(),
            Event::Text(t) => {
                if let Some(node) = stack.last_mut() {
                    node.text.push_str(&t.xml10_content());
                }
                None
            }
            Event::CData(t) => {
                if let Some(node) = stack.last_mut() {
                    node.text.push_str(&t.xml10_content());
                }
                None
            }
            Event::GeneralRef(r) => {
                if let Some(node) = stack.last_mut() {
                    if let Ok(Some(c)) = r.resolve_char_ref() {
                        node.text.push(c);
                    } else if let Some(s) =
                        quick_xml::escape::resolve_predefined_entity(&r.xml10_content())
                    {
                        node.text.push_str(s);
                    }
                }
                None
            }
            Event::Eof => return Err(decode(Reason::TruncatedXml)),
            _ => None,
        };
        if let Some(node) = closed {
            match stack.last_mut() {
                Some(parent) => parent.attach(node),
                None => {
                    let mut root = Map::new();
                    root.insert(node.name, Value::Object(node.fields));
                    return Ok(Value::Object(root));
                }
            }
        }
    }
}
