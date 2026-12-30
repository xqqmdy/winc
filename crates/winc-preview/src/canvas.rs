//! Parsing and field-preserving editing of Obsidian JSON Canvas documents.

use std::collections::HashMap;
use winc_config::Json;

/// Upper bound for a canvas source in bytes.
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_NODES: usize = 4096;
const MAX_EDGES: usize = 8192;

/// One of the four connection points on a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Top edge.
    Top,
    /// Right edge.
    Right,
    /// Bottom edge.
    Bottom,
    /// Left edge.
    Left,
}

impl Side {
    /// JSON Canvas spelling.
    pub fn key(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Left => "left",
        }
    }

    fn parse(value: Option<&Json>) -> Option<Self> {
        match value?.as_str()? {
            "top" => Some(Self::Top),
            "right" => Some(Self::Right),
            "bottom" => Some(Self::Bottom),
            "left" => Some(Self::Left),
            _ => None,
        }
    }
}

/// The content of a Canvas node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    /// Markdown source.
    Text(String),
    /// A vault-relative file and optional heading or block.
    File(String, Option<String>),
    /// External URL.
    Link(String),
    /// Group label.
    Group(String),
    /// An extension node with an unrecognized type.
    Other(String),
}

impl Content {
    fn fields(&self) -> (&str, &str, &str) {
        match self {
            Self::Text(s) => ("text", "text", s),
            Self::File(s, _) => ("file", "file", s),
            Self::Link(s) => ("link", "url", s),
            Self::Group(s) => ("group", "label", s),
            Self::Other(s) => (s, "label", ""),
        }
    }
}

/// A card in document order.
#[derive(Clone, Debug)]
pub struct Node {
    /// Stable Canvas ID.
    pub id: String,
    /// Position and dimensions in canvas units, as x, y, width, height.
    pub rect: [f32; 4],
    /// Preset color number or CSS hex color.
    pub color: Option<String>,
    /// Card contents.
    pub content: Content,
}

/// A connection between two cards.
#[derive(Clone, Debug)]
pub struct Edge {
    /// Stable Canvas ID.
    pub id: String,
    /// Source and destination node indices.
    pub nodes: [usize; 2],
    /// Explicit sides, if specified.
    pub sides: [Option<Side>; 2],
    /// Arrowhead at each end.
    pub arrows: [bool; 2],
    /// Optional label.
    pub label: String,
    /// Preset color number or CSS hex color.
    pub color: Option<String>,
}

/// A parsed Canvas, retaining the original fields for writeback.
#[derive(Clone, Debug)]
pub struct Canvas {
    raw: Json,
    /// Nodes in stacking order.
    pub nodes: Vec<Node>,
    /// Links with valid endpoints.
    pub edges: Vec<Edge>,
}

/// A single operation on a Canvas document.
pub enum Edit<'a> {
    /// Replace a node's position and size.
    Bounds(&'a str, [f32; 4]),
    /// Change the text, link, file reference or group label.
    Content(&'a str, &'a str),
    /// Insert a new node with the given ID.
    AddNode(&'a str, [f32; 4], Content),
    /// Delete a node and its incident edges.
    RemoveNode(&'a str),
    /// Insert an edge with explicit endpoints and sides.
    AddEdge(&'a str, (&'a str, Side), (&'a str, Side)),
    /// Delete an edge.
    RemoveEdge(&'a str),
}

fn string(item: &Json, key: &str) -> Option<String> {
    item.get(key)?.as_str().map(str::to_owned)
}

fn count(root: &Json, key: &str, limit: usize) -> Result<usize, String> {
    if let Some(value) = root.get(key) {
        let items = value
            .as_array()
            .ok_or_else(|| format!("{key} must be an array"))?;
        if items.len() > limit {
            return Err(format!("too many {key}"));
        }
        Ok(items.len())
    } else {
        Ok(0)
    }
}

fn geometry(value: Option<&Json>, key: &str) -> Option<f32> {
    let n = value?.as_number()?;
    (n.abs() <= 100_000_000.0 && (matches!(key, "x" | "y") || n > 0.0)).then_some(n as f32)
}

impl Canvas {
    /// Parse a JSON Canvas, tolerating extra fields and dangling edges.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid JSON, malformed cards or an oversized canvas.
    pub fn parse(source: &str) -> Result<Self, String> {
        if source.len() > MAX_BYTES {
            return Err("Canvas exceeds the preview size limit".into());
        }
        let raw = Json::parse(source.strip_prefix('\u{feff}').unwrap_or(source))
            .filter(|raw| raw.as_object().is_some())
            .ok_or("Expected a JSON Canvas object")?;
        let n = count(&raw, "nodes", MAX_NODES)?;
        let e = count(&raw, "edges", MAX_EDGES)?;
        let mut nodes = Vec::with_capacity(n);
        let mut index = HashMap::with_capacity(n);
        for item in raw
            .get("nodes")
            .and_then(Json::as_array)
            .unwrap_or_default()
        {
            let id = string(item, "id")
                .filter(|s| !s.is_empty())
                .ok_or("Missing node ID")?;
            if index.insert(id.clone(), nodes.len()).is_some() {
                return Err(format!("Duplicate node ID: {id}"));
            }
            let mut rect = [0.0; 4];
            for (out, key) in rect.iter_mut().zip(["x", "y", "width", "height"]) {
                *out = geometry(item.get(key), key)
                    .ok_or_else(|| format!("Invalid {key} on node {id}"))?;
            }
            let kind = string(item, "type").ok_or("Missing node type")?;
            let content = match kind.as_str() {
                "text" => Content::Text(string(item, "text").unwrap_or_default()),
                "file" => Content::File(
                    string(item, "file").unwrap_or_default(),
                    string(item, "subpath"),
                ),
                "link" => Content::Link(string(item, "url").unwrap_or_default()),
                "group" => Content::Group(string(item, "label").unwrap_or_default()),
                _ => Content::Other(kind),
            };
            nodes.push(Node {
                id,
                rect,
                color: string(item, "color"),
                content,
            });
        }
        let mut edges = Vec::with_capacity(e);
        let mut ids = std::collections::HashSet::with_capacity(e);
        for item in raw
            .get("edges")
            .and_then(Json::as_array)
            .unwrap_or_default()
        {
            let id = string(item, "id")
                .filter(|s| !s.is_empty())
                .ok_or("Missing edge ID")?;
            if !ids.insert(id.clone()) {
                return Err(format!("Duplicate edge ID: {id}"));
            }
            let end = |key: &str| {
                item.get(key)
                    .and_then(Json::as_str)
                    .and_then(|id| index.get(id))
                    .copied()
            };
            let (Some(from), Some(to)) = (end("fromNode"), end("toNode")) else {
                continue;
            };
            edges.push(Edge {
                id,
                nodes: [from, to],
                sides: ["fromSide", "toSide"].map(|key| Side::parse(item.get(key))),
                arrows: [
                    item.get("fromEnd").and_then(Json::as_str) == Some("arrow"),
                    item.get("toEnd").and_then(Json::as_str) != Some("none"),
                ],
                label: string(item, "label").unwrap_or_default(),
                color: string(item, "color"),
            });
        }
        Ok(Self { raw, nodes, edges })
    }

    /// Return a JSON document with one edit applied, keeping unrecognized fields.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid geometry, a missing element or exceeded limits.
    pub fn edited(&self, edit: Edit<'_>) -> Result<String, String> {
        let mut raw = self.raw.clone();
        let Json::Object(root) = &mut raw else {
            return Err("Expected a JSON Canvas object".into());
        };
        let rect_fields = |fields: &mut std::collections::BTreeMap<String, Json>,
                           rect: [f32; 4]|
         -> Result<(), String> {
            for (key, n) in ["x", "y", "width", "height"].into_iter().zip(rect) {
                let value = Json::Number(f64::from(n.round()));
                geometry(Some(&value), key).ok_or("Invalid card geometry")?;
                fields.insert(key.into(), value);
            }
            Ok(())
        };
        match edit {
            Edit::Bounds(id, rect) => rect_fields(find_mut(items(root, "nodes")?, id)?, rect)?,
            Edit::Content(id, value) => {
                let node = self
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .ok_or("Card not found")?;
                if matches!(node.content, Content::Other(_)) {
                    return Err("Unsupported card type".into());
                }
                let fields = find_mut(items(root, "nodes")?, id)?;
                if matches!(node.content, Content::File(..))
                    && fields.get("file").and_then(Json::as_str) != Some(value)
                {
                    fields.remove("subpath");
                }
                fields.insert(node.content.fields().1.into(), Json::String(value.into()));
            }
            Edit::AddNode(id, rect, content) => {
                let (kind, key, value) = content.fields();
                let mut fields = std::collections::BTreeMap::from([
                    ("id".into(), Json::String(id.into())),
                    ("type".into(), Json::String(kind.into())),
                    (key.into(), Json::String(value.into())),
                ]);
                rect_fields(&mut fields, rect)?;
                if let Content::File(_, Some(subpath)) = content {
                    fields.insert("subpath".into(), Json::String(subpath));
                }
                items(root, "nodes")?.push(Json::Object(fields));
            }
            Edit::RemoveNode(id) => {
                items(root, "nodes")?
                    .retain(|item| item.get("id").and_then(Json::as_str) != Some(id));
                items(root, "edges")?.retain(|item| {
                    ["fromNode", "toNode"]
                        .iter()
                        .all(|key| item.get(key).and_then(Json::as_str) != Some(id))
                });
            }
            Edit::AddEdge(id, (from, from_side), (to, to_side)) => {
                if ![from, to]
                    .iter()
                    .all(|id| self.nodes.iter().any(|node| node.id == *id))
                {
                    return Err("Connection endpoint not found".into());
                }
                items(root, "edges")?.push(Json::object([
                    ("id", Json::String(id.into())),
                    ("fromNode", Json::String(from.into())),
                    ("fromSide", Json::String(from_side.key().into())),
                    ("toNode", Json::String(to.into())),
                    ("toSide", Json::String(to_side.key().into())),
                ]));
            }
            Edit::RemoveEdge(id) => items(root, "edges")?
                .retain(|item| item.get("id").and_then(Json::as_str) != Some(id)),
        }
        let output = format!("{}\n", raw.write(0));
        Self::parse(&output)?;
        Ok(output)
    }
}

fn items<'a>(
    root: &'a mut std::collections::BTreeMap<String, Json>,
    key: &str,
) -> Result<&'a mut Vec<Json>, String> {
    match root
        .entry(key.into())
        .or_insert_with(|| Json::Array(Vec::new()))
    {
        Json::Array(items) => Ok(items),
        _ => Err(format!("{key} must be an array")),
    }
}

fn find_mut<'a>(
    items: &'a mut [Json],
    id: &str,
) -> Result<&'a mut std::collections::BTreeMap<String, Json>, String> {
    items
        .iter_mut()
        .find_map(|item| match item {
            Json::Object(fields) if fields.get("id").and_then(Json::as_str) == Some(id) => {
                Some(fields)
            }
            _ => None,
        })
        .ok_or_else(|| "Card not found".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_preserves_extension_fields_and_removes_incident_edges() {
        let source = r##"{"extra":{"test":true},"nodes":[{"id":"a","type":"text","text":"foo","x":0,"y":-4,"width":50,"height":80,"color":"4","extra":42},{"id":"b","type":"file","file":"A.md","subpath":"#A","x":200,"y":0,"width":50,"height":80}],"edges":[]}"##;
        let c = Canvas::parse(source).unwrap();
        let result = c.edited(Edit::Bounds("a", [10., 20., 100., 60.])).unwrap();
        let c = Canvas::parse(&result).unwrap();
        assert_eq!(c.nodes[0].rect, [10., 20., 100., 60.]);
        assert!(result.contains("\"extra\""));
        assert!(result.contains("42"));
        let c = Canvas::parse(
            &c.edited(Edit::AddEdge("e", ("a", Side::Right), ("b", Side::Left)))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(c.edges[0].nodes, [0, 1]);
        let c = Canvas::parse(&c.edited(Edit::RemoveNode("a")).unwrap()).unwrap();
        assert!(c.edges.is_empty());
        assert_eq!(c.nodes[0].id, "b");
    }
}
