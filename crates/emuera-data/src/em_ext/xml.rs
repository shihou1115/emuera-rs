use super::xpath::XPathExpr;
use quick_xml::{Reader, events::Event};
use serde::{Deserialize, Serialize};
use std::fmt;

/// An arena slot that remains stable for the lifetime of a node.
pub type NodeId = usize;

/// A node or an attribute index within an element.
pub type XmlTarget = (NodeId, Option<usize>);

/// An XML parsing, selection, or mutation error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlError(String);

impl XmlError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for XmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for XmlError {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) enum NodeKind {
    Document,
    Element {
        name: String,
        attrs: Vec<(String, String)>,
        #[serde(default)]
        is_empty: bool,
    },
    Text(String),
    CData(String),
    Comment(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct XmlNode {
    pub(crate) parent: Option<NodeId>,
    pub(crate) children: Vec<NodeId>,
    pub(crate) kind: NodeKind,
}

/// A mutable XML tree with stable arena node IDs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmXmlDoc {
    nodes: Vec<Option<XmlNode>>,
}

impl Default for EmXmlDoc {
    fn default() -> Self {
        Self {
            nodes: vec![Some(XmlNode {
                parent: None,
                children: Vec::new(),
                kind: NodeKind::Document,
            })],
        }
    }
}

/// Escapes XML character data.
pub fn escape_xml_text(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\r', "&#xD;")
}

/// Escapes a double-quoted XML attribute value.
pub fn escape_xml_attribute(text: &str) -> String {
    escape_xml_text(text)
        .replace('"', "&quot;")
        .replace('\n', "&#xA;")
        .replace('\t', "&#x9;")
}

fn parse_error(err: impl fmt::Display) -> XmlError {
    XmlError::new(err.to_string())
}

pub(crate) fn is_xml_char(ch: char) -> bool {
    matches!(ch, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
}

/// Same answer as `text.chars().all(is_xml_char)`, a byte at a time: a `str` holds no
/// surrogates, so only C0 controls other than tab and newlines, and U+FFFE/U+FFFF (EF BF BE/BF)
/// fall outside the XML character range.
fn all_xml_chars(text: &str) -> bool {
    let bytes = text.as_bytes();
    let suspect = |b: u8| (b < 0x20) & (b != b'\t') & (b != b'\n') & (b != b'\r') | (b == 0xEF);
    let mut chunks = bytes.chunks(32);
    let mut start = 0;
    chunks.all(|chunk| {
        let clean = !chunk.iter().fold(false, |any, &b| any | suspect(b));
        let ok = clean || chunk.iter().enumerate().all(|(offset, &b)| match b {
            b'\t' | b'\n' | b'\r' => true,
            0..0x20 => false,
            0xEF => {
                let at = start + offset;
                !(bytes.get(at + 1) == Some(&0xBF) && bytes.get(at + 2).is_some_and(|&next| next >= 0xBE))
            }
            _ => true,
        });
        start += chunk.len();
        ok
    })
}

fn check_chars(text: &str) -> Result<(), XmlError> {
    if all_xml_chars(text) {
        Ok(())
    } else {
        Err(XmlError::new("invalid XML character"))
    }
}

fn name_start(ch: char) -> bool {
    matches!(ch, ':' | '_' | 'A'..='Z' | 'a'..='z' | '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{f6}' | '\u{f8}'..='\u{2ff}'
        | '\u{370}'..='\u{37d}' | '\u{37f}'..='\u{1fff}' | '\u{200c}'..='\u{200d}' | '\u{2070}'..='\u{218f}'
        | '\u{2c00}'..='\u{2fef}' | '\u{3001}'..='\u{d7ff}' | '\u{f900}'..='\u{fdcf}' | '\u{fdf0}'..='\u{fffd}'
        | '\u{10000}'..='\u{effff}')
}

pub(crate) fn check_name(name: &str) -> Result<(), XmlError> {
    if let [first, rest @ ..] = name.as_bytes()
        && (first.is_ascii_alphabetic() || matches!(first, b':' | b'_'))
        && rest.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-' | b'.'))
    {
        return Ok(());
    }
    let mut chars = name.chars();
    if chars.next().is_some_and(name_start) && chars.all(|ch| {
        name_start(ch) || matches!(ch, '-' | '.' | '0'..='9' | '\u{b7}' | '\u{300}'..='\u{36f}' | '\u{203f}'..='\u{2040}')
    }) {
        Ok(())
    } else {
        Err(XmlError::new("invalid XML name"))
    }
}

impl EmXmlDoc {
    /// Creates an empty XML document.
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses a single-root XML document.
    pub fn parse(xml: &str) -> Result<Self, XmlError> {
        let doc = Self::parse_nodes(xml, true)?;
        doc.check_document(true)?;
        Ok(doc)
    }

    fn parse_nodes(xml: &str, allow_decl: bool) -> Result<Self, XmlError> {
        check_chars(xml)?;
        let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
        let normalized;
        let xml = if xml.contains('\r') {
            normalized = xml.replace("\r\n", "\n").replace('\r', "\n");
            normalized.as_str()
        } else { xml };
        let mut reader = Reader::from_str(xml);
        reader.config_mut().enable_all_checks(true);
        let mut doc = Self::new();
        let mut parent = 0;
        loop {
            let event = reader.read_event().map_err(parse_error)?;
            match event {
                Event::Start(ref element) | Event::Empty(ref element) => {
                    let name = element.name().as_ref().to_owned();
                    check_name(&name)?;
                    let mut attrs = Vec::new();
                    for attr in element.attributes() {
                        let attr = attr.map_err(parse_error)?;
                        let key = attr.key.as_ref();
                        check_name(key)?;
                        let value = attr.value.as_ref();
                        if value.contains('<') {
                            return Err(XmlError::new("unescaped '<' in an XML attribute"));
                        }
                        let value = value.replace(['\t', '\n'], " ");
                        let value = quick_xml::escape::unescape(&value).map_err(parse_error)?;
                        check_chars(&value)?;
                        attrs.push((key.to_owned(), value.into_owned()));
                    }
                    let is_empty = matches!(event, Event::Empty(_));
                    let id = doc.append(parent, NodeKind::Element { name, attrs, is_empty });
                    if !is_empty {
                        parent = id;
                    }
                }
                Event::End(_) => parent = doc.node(parent).and_then(|node| node.parent)
                    .ok_or_else(|| XmlError::new("unmatched closing tag"))?,
                Event::Text(value) => {
                    let value = value.as_ref();
                    if value.contains("]]>") {
                        return Err(XmlError::new("unescaped ']]>' in XML text"));
                    }
                    doc.append_text(parent, value);
                }
                Event::GeneralRef(value) => {
                    let value = value.as_ref();
                    let entity = format!("&{value};");
                    let value = quick_xml::escape::unescape(&entity).map_err(parse_error)?;
                    check_chars(&value)?;
                    doc.append_text(parent, &value);
                }
                Event::CData(value) => {
                    doc.append(parent, NodeKind::CData(value.as_ref().to_owned()));
                }
                Event::Comment(value) => {
                    let value = value.as_ref().to_owned();
                    if value.ends_with('-') {
                        return Err(XmlError::new("invalid XML comment"));
                    }
                    doc.append(parent, NodeKind::Comment(value));
                }
                Event::Decl(_) if allow_decl && parent == 0 && reader.buffer_position() as usize == xml.find("?>").unwrap_or(0) + 2 && xml.starts_with("<?xml") => {}
                Event::Eof if parent == 0 => return Ok(doc),
                Event::Eof => return Err(XmlError::new("unclosed XML element")),
                _ => return Err(XmlError::new("unsupported or misplaced XML declaration")),
            }
        }
    }

    fn append_text(&mut self, parent: NodeId, text: &str) {
        if let Some(last) = self.nodes[parent].as_ref().unwrap().children.last().copied()
            && let NodeKind::Text(value) = &mut self.node_mut(last).kind
        {
            value.push_str(text);
            return;
        }
        self.append(parent, NodeKind::Text(text.to_owned()));
    }

    fn check_document(&self, require_root: bool) -> Result<(), XmlError> {
        let root = self.node(0).unwrap();
        let mut elements = 0;
        for child in &root.children {
            match &self.node(*child).unwrap().kind {
                NodeKind::Element { .. } => elements += 1,
                NodeKind::Text(value) if value.trim_matches([' ', '\t', '\r', '\n']).is_empty() => {}
                NodeKind::Comment(_) => {}
                _ => return Err(XmlError::new("invalid document child")),
            }
        }
        if elements > 1 || (require_root && elements != 1) {
            return Err(XmlError::new("XML document requires one root element"));
        }
        Ok(())
    }

    pub(crate) fn node(&self, id: NodeId) -> Option<&XmlNode> {
        self.nodes.get(id)?.as_ref()
    }

    fn node_mut(&mut self, id: NodeId) -> &mut XmlNode {
        self.nodes[id].as_mut().unwrap()
    }

    fn append(&mut self, parent: NodeId, kind: NodeKind) -> NodeId {
        if let NodeKind::Element { is_empty, .. } = &mut self.node_mut(parent).kind {
            *is_empty = false;
        }
        let id = self.nodes.len();
        self.nodes.push(Some(XmlNode { parent: Some(parent), children: Vec::new(), kind }));
        self.node_mut(parent).children.push(id);
        id
    }

    fn import(&mut self, source: &Self, from: NodeId, parent: NodeId) -> NodeId {
        let node = source.node(from).unwrap();
        let id = self.append(parent, node.kind.clone());
        for &child in &node.children {
            self.import(source, child, id);
        }
        id
    }

    fn detach(&mut self, id: NodeId) {
        if let Some(parent) = self.node(id).and_then(|node| node.parent) {
            self.node_mut(parent).children.retain(|child| *child != id);
            self.tombstone(id);
        }
    }

    fn tombstone(&mut self, id: NodeId) {
        if let Some(node) = self.nodes[id].take() {
            for child in node.children {
                self.tombstone(child);
            }
        }
    }

    fn clear_children(&mut self, id: NodeId) {
        for child in std::mem::take(&mut self.node_mut(id).children) {
            self.tombstone(child);
        }
    }

    pub(crate) fn attrs(&self, id: NodeId) -> &[(String, String)] {
        match self.node(id).map(|node| &node.kind) {
            Some(NodeKind::Element { attrs, .. }) => attrs,
            _ => &[],
        }
    }

    pub(crate) fn attributes(&self, (id, attr): XmlTarget) -> impl Iterator<Item = (&str, &str)> + '_ {
        let attrs = if attr.is_none() { self.attrs(id) } else { &[] };
        attrs.iter().map(|(name, value)| (name.as_str(), value.as_str()))
    }

    pub(crate) fn element_children(&self, (id, attr): XmlTarget) -> impl Iterator<Item = XmlTarget> + '_ {
        self.node(id).filter(|_| attr.is_none()).into_iter()
            .flat_map(|node| &node.children)
            .filter(|&&child| matches!(self.node(child).unwrap().kind, NodeKind::Element { .. }))
            .map(|&child| (child, None))
    }

    pub(crate) fn parent(&self, (id, attr): XmlTarget) -> Option<XmlTarget> {
        let node = self.node(id)?;
        if let Some(index) = attr {
            self.attrs(id).get(index).map(|_| (id, None))
        } else {
            node.parent.map(|parent| (parent, None))
        }
    }

    fn attrs_mut(&mut self, id: NodeId) -> Result<&mut Vec<(String, String)>, XmlError> {
        match &mut self.node_mut(id).kind {
            NodeKind::Element { attrs, .. } => Ok(attrs),
            _ => Err(XmlError::new("expected an element")),
        }
    }

    /// Evaluates an XPath expression from the document node.
    pub fn select(&self, xpath: &str) -> Result<Vec<XmlTarget>, XmlError> {
        self.select_from(xpath, (0, None))
    }

    /// Evaluates an XPath expression relative to a node or attribute.
    pub fn select_from(&self, xpath: &str, target: XmlTarget) -> Result<Vec<XmlTarget>, XmlError> {
        Ok(XPathExpr::parse(xpath)?.evaluate(self, target))
    }

    /// Returns the node name or the attribute name.
    pub fn node_name(&self, (id, attr): XmlTarget) -> String {
        if let Some(index) = attr {
            return self.attrs(id).get(index).map(|(name, _)| name.clone()).unwrap_or_default();
        }
        match self.node(id).map(|node| &node.kind) {
            Some(NodeKind::Element { name, .. }) => name.clone(),
            Some(NodeKind::Document) => "#document".into(),
            Some(NodeKind::Text(_)) => "#text".into(),
            Some(NodeKind::CData(_)) => "#cdata-section".into(),
            Some(NodeKind::Comment(_)) => "#comment".into(),
            None => String::new(),
        }
    }

    /// Returns the value of an attribute, text, CDATA, or comment.
    pub fn node_value(&self, (id, attr): XmlTarget) -> Option<String> {
        if let Some(index) = attr {
            return self.attrs(id).get(index).map(|(_, value)| value.clone());
        }
        match &self.node(id)?.kind {
            NodeKind::Text(value) | NodeKind::CData(value) | NodeKind::Comment(value) => Some(value.clone()),
            _ => None,
        }
    }

    /// Returns descendant text and CDATA, or the value of a leaf.
    pub fn inner_text(&self, target: XmlTarget) -> String {
        if let Some(value) = self.node_value(target) {
            return value;
        }
        let mut result = String::new();
        self.write_text(target.0, &mut result);
        result
    }

    fn write_text(&self, id: NodeId, result: &mut String) {
        if let Some(node) = self.node(id) {
            match &node.kind {
                NodeKind::Text(value) | NodeKind::CData(value) => result.push_str(value),
                NodeKind::Comment(_) => {}
                _ => {
                    for &child in &node.children {
                        self.write_text(child, result);
                    }
                }
            }
        }
    }

    /// Serializes the children or the escaped content of an attribute.
    pub fn inner_xml(&self, (id, attr): XmlTarget) -> String {
        if let Some(index) = attr {
            return self.attrs(id).get(index).map(|(_, value)| escape_xml_attribute(value))
                .unwrap_or_default();
        }
        let mut result = String::new();
        if let Some(node) = self.node(id) {
            for &child in &node.children {
                self.write_node(child, &mut result);
            }
        }
        result
    }

    /// Serializes the selected node or attribute.
    pub fn outer_xml(&self, (id, attr): XmlTarget) -> String {
        if let Some(index) = attr {
            return self.attrs(id).get(index).map(|(name, value)| format!(r#"{name}="{}""#, escape_xml_attribute(value)))
                .unwrap_or_default();
        }
        let mut result = String::new();
        self.write_node(id, &mut result);
        result
    }

    fn write_node(&self, id: NodeId, result: &mut String) {
        let Some(node) = self.node(id) else { return };
        match &node.kind {
            NodeKind::Document => {
                for &child in &node.children {
                    self.write_node(child, result);
                }
            }
            NodeKind::Element { name, attrs, is_empty } => {
                result.push('<');
                result.push_str(name);
                for (key, value) in attrs {
                    result.push(' ');
                    result.push_str(key);
                    result.push_str("=\"");
                    result.push_str(&escape_xml_attribute(value));
                    result.push('"');
                }
                if node.children.is_empty() && *is_empty {
                    result.push_str(" />");
                } else {
                    result.push('>');
                    for &child in &node.children {
                        self.write_node(child, result);
                    }
                    result.push_str("</");
                    result.push_str(name);
                    result.push('>');
                }
            }
            NodeKind::Text(value) => result.push_str(&escape_xml_text(value)),
            NodeKind::CData(value) => {
                result.push_str("<![CDATA[");
                result.push_str(value);
                result.push_str("]]>");
            }
            NodeKind::Comment(value) => {
                result.push_str("<!--");
                result.push_str(value);
                result.push_str("-->");
            }
        }
    }

    fn edit(
        &mut self,
        xpath: &str,
        all: bool,
        edit: impl FnOnce(&mut Self, Vec<XmlTarget>) -> Result<(), XmlError>,
    ) -> Result<usize, XmlError> {
        let targets = self.select(xpath)?;
        let count = targets.len();
        if count == 0 || (count > 1 && !all) {
            return Ok(count);
        }
        let had_root = self.node(0).is_some_and(|root| {
            root.children
                .iter()
                .any(|&child| matches!(self.node(child).unwrap().kind, NodeKind::Element { .. }))
        });
        let mut draft = self.clone();
        edit(&mut draft, targets)?;
        draft.check_document(had_root)?;
        *self = draft;
        Ok(count)
    }

    /// Sets matching nodes' value, inner text, or inner XML.
    pub fn set(&mut self, xpath: &str, do_set_all: bool, output_type: i64, value: &str) -> Result<usize, XmlError> {
        self.edit(xpath, do_set_all, |doc, targets| {
            check_chars(value)?;
            let fragment = (output_type == 2).then(|| Self::parse_nodes(value, false)).transpose()?;
            for (id, attr) in targets.into_iter().rev() {
                if let Some(index) = attr {
                    let val = if let Some(fragment) = &fragment {
                        if fragment.node(0).unwrap().children.iter().any(|&child| !matches!(fragment.node(child).unwrap().kind, NodeKind::Text(_))) {
                            return Err(XmlError::new("invalid attribute XML"));
                        }
                        fragment.inner_text((0, None))
                    } else {
                        value.to_owned()
                    };
                    doc.attrs_mut(id)?[index].1 = val;
                    continue;
                }
                match (&mut doc.node_mut(id).kind, output_type) {
                    (NodeKind::Document | NodeKind::Element { .. }, 2) => {
                        let source = fragment.as_ref().unwrap();
                        doc.clear_children(id);
                        for &child in &source.node(0).unwrap().children {
                            doc.import(source, child, id);
                        }
                    }
                    (NodeKind::Element { is_empty, .. }, 1) => {
                        *is_empty = false;
                        doc.clear_children(id);
                        if !value.is_empty() {
                            doc.append_text(id, value);
                        }
                    }
                    (_, 2) => return Err(XmlError::new("node does not support inner XML")),
                    (NodeKind::Text(text), _) => value.clone_into(text),
                    (NodeKind::CData(text), _) if !value.contains("]]>") => value.clone_into(text),
                    (NodeKind::Comment(text), _) if !value.contains("--") && !value.ends_with('-') => value.clone_into(text),
                    _ => return Err(XmlError::new("invalid node value")),
                }
            }
            Ok(())
        })
    }

    fn element_root(&self) -> NodeId {
        *self.node(0).unwrap().children.iter()
            .find(|&&id| matches!(self.node(id).unwrap().kind, NodeKind::Element { .. }))
            .unwrap()
    }

    /// Appends a parsed element or inserts it before or after a selected node.
    /// Attribute targets append text or apply supplied name/value pairs.
    pub fn add_node(
        &mut self,
        xpath: &str,
        do_set_all: bool,
        method_type: i64,
        new_xml: &str,
        attributes: &[(String, String)],
    ) -> Result<usize, XmlError> {
        self.edit(xpath, do_set_all, |doc, targets| {
            let parsed = targets.iter().any(|target| target.1.is_none()).then(|| Self::parse(new_xml)).transpose()?;
            for (id, attr) in targets.into_iter().rev() {
                if let Some(index) = attr {
                    if method_type != 0 {
                        return Err(XmlError::new("expected a child insertion"));
                    }
                    if attributes.is_empty() {
                        let (name, value) = doc.attrs(id)[index].clone();
                        if new_xml.is_empty() {
                            return Err(XmlError::new("missing attribute name or value"));
                        }
                        doc.insert_attribute((id, None), 0, &name, &(value + new_xml))?;
                    } else {
                        for (name, value) in attributes {
                            doc.insert_attribute((id, None), 0, name, value)?;
                        }
                    }
                    continue;
                }
                let source = parsed.as_ref().unwrap();
                let (parent, index) = match method_type {
                    0 if matches!(doc.node(id).unwrap().kind, NodeKind::Document | NodeKind::Element { .. }) => {
                        (id, doc.node(id).unwrap().children.len())
                    }
                    1 | 2 => {
                        let parent = doc.node(id).unwrap().parent.filter(|parent| *parent != 0)
                            .ok_or_else(|| XmlError::new("cannot insert beside the document root"))?;
                        let index = doc.child_index(parent, id) + usize::from(method_type == 2);
                        (parent, index)
                    }
                    _ => return Err(XmlError::new("invalid node insertion method or target")),
                };
                let imported = doc.import_at(source, source.element_root(), parent, index);
                for (name, value) in attributes {
                    doc.insert_attribute((imported, None), 0, name, value)?;
                }
            }
            Ok(())
        })
    }

    fn child_index(&self, parent: NodeId, child: NodeId) -> usize {
        self.node(parent).unwrap().children.iter().position(|&id| id == child).unwrap()
    }

    fn import_at(&mut self, source: &Self, from: NodeId, parent: NodeId, index: usize) -> NodeId {
        let id = self.import(source, from, parent);
        let children = &mut self.node_mut(parent).children;
        children.pop();
        children.insert(index, id);
        id
    }

    /// Removes matching non-root nodes or attributes.
    pub fn remove_node(&mut self, xpath: &str, do_set_all: bool) -> Result<usize, XmlError> {
        let targets = self.select(xpath)?;
        let removable: Vec<_> = targets
            .into_iter()
            .filter(|&(id, attr)| {
                attr.is_some() || (id != 0 && self.node(id).and_then(|node| node.parent) != Some(0))
            })
            .collect();
        let count = removable.len();
        if count == 0 || (count > 1 && !do_set_all) {
            return Ok(count);
        }
        let mut draft = self.clone();
        for (id, attr) in removable.into_iter().rev() {
            if let Some(index) = attr {
                draft.attrs_mut(id)?.remove(index);
            } else {
                draft.detach(id);
            }
        }
        let had_root = self.node(0).is_some_and(|root| {
            root.children
                .iter()
                .any(|&child| matches!(self.node(child).unwrap().kind, NodeKind::Element { .. }))
        });
        draft.check_document(had_root)?;
        *self = draft;
        Ok(count)
    }

    /// Replaces the document content with a parsed XML document.
    pub fn replace_root(&mut self, new_xml: &str) -> Result<usize, XmlError> {
        let source = Self::parse(new_xml)?;
        self.clear_children(0);
        for &child in &source.node(0).unwrap().children {
            self.import(&source, child, 0);
        }
        Ok(1)
    }

    /// Replaces matching nodes with copies of a parsed element.
    pub fn replace_xpath(&mut self, xpath: &str, new_xml: &str, do_set_all: bool) -> Result<usize, XmlError> {
        self.edit(xpath, do_set_all, |doc, targets| {
            let source = Self::parse(new_xml)?;
            let root = source.element_root();
            for (id, attr) in targets.into_iter().rev() {
                if attr.is_some() {
                    return Err(XmlError::new("cannot replace an attribute with an element"));
                }
                if id == 0 {
                    doc.clear_children(0);
                    doc.import(&source, root, 0);
                } else {
                    let parent = doc.node(id).unwrap().parent.unwrap();
                    let index = doc.child_index(parent, id);
                    doc.detach(id);
                    doc.import_at(&source, root, parent, index);
                }
            }
            Ok(())
        })
    }

    fn insert_attribute(&mut self, (id, target): XmlTarget, method: i64, name: &str, value: &str) -> Result<(), XmlError> {
        check_name(name)?;
        check_chars(value)?;
        let attrs = self.attrs_mut(id)?;
        let old = attrs.iter().position(|(key, _)| key == name);
        match (method, target) {
            (0, None) => {
                if let Some(old) = old {
                    value.clone_into(&mut attrs[old].1);
                } else {
                    attrs.push((name.to_owned(), value.to_owned()));
                }
            }
            (1 | 2, Some(target)) => {
                let mut index = target + usize::from(method == 2);
                if let Some(old) = old {
                    attrs.remove(old);
                    index -= usize::from(old < index);
                }
                attrs.insert(index, (name.to_owned(), value.to_owned()));
            }
            _ => return Err(XmlError::new("invalid attribute insertion method or target")),
        }
        Ok(())
    }

    /// Sets, prepends, or appends an attribute relative to selected nodes.
    pub fn add_attribute(&mut self, xpath: &str, do_set_all: bool, method_type: i64, name: &str, value: &str) -> Result<usize, XmlError> {
        self.edit(xpath, do_set_all, |doc, targets| {
            let named_targets: Vec<_> = targets.iter().map(|&(id, attr)| {
                (id, attr.map(|index| doc.attrs(id)[index].0.clone()))
            }).collect();
            for (id, target) in named_targets {
                let index = target.map(|key| doc.attrs(id).iter().position(|(name, _)| name == &key).unwrap());
                doc.insert_attribute((id, index), method_type, name, value)?;
            }
            Ok(())
        })
    }

    /// Removes matching attributes.
    pub fn remove_attribute(&mut self, xpath: &str, do_set_all: bool) -> Result<usize, XmlError> {
        self.edit(xpath, do_set_all, |doc, targets| {
            for (id, attr) in targets.into_iter().rev() {
                let index = attr.ok_or_else(|| XmlError::new("expected an attribute"))?;
                doc.attrs_mut(id)?.remove(index);
            }
            Ok(())
        })
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    const DOCUMENT: &str = "<root><group><item code='ab'>one<value>8</value></item><item code='ac'><value>2</value></item></group><group><item>three</item><item code='bd'><value>5</value></item></group></root>";

    fn first(doc: &EmXmlDoc, xpath: &str) -> XmlTarget {
        let matches = doc.select(xpath).unwrap();
        assert_eq!(matches.len(), 1, "{xpath}");
        matches[0]
    }

    #[test]
    fn document_accessors_and_node_serialization() {
        let doc = EmXmlDoc::parse("\u{feff}<?xml version='1.0'?><root name='&quot;&amp;&lt;&gt;'>a&amp;&lt;&gt;<![CDATA[raw<&]]><!--ignore--><file name='A.txt'/></root>").unwrap();
        let root = first(&doc, "/root");
        let attr = first(&doc, "/root/@name");
        let file = first(&doc, "/root/file");
        let text = first(&doc, "/root/text()[1]");
        let cdata = first(&doc, "/root/text()[last()]");
        let comment = first(&doc, "/root/node()[3]");
        assert_eq!(doc.node_name((0, None)), "#document");
        assert_eq!(doc.node_name(root), "root");
        assert_eq!(doc.node_name(attr), "name");
        assert_eq!(doc.node_name(text), "#text");
        assert_eq!(doc.node_name(cdata), "#cdata-section");
        assert_eq!(doc.node_name(comment), "#comment");
        assert_eq!(doc.node_value(root), None);
        assert_eq!(doc.node_value(attr).as_deref(), Some("\"&<>"));
        assert_eq!(doc.node_value(text).as_deref(), Some("a&<>"));
        assert_eq!(doc.node_value(comment).as_deref(), Some("ignore"));
        assert_eq!(doc.inner_text(root), "a&<>raw<&");
        assert_eq!(doc.inner_xml(root), "a&amp;&lt;&gt;<![CDATA[raw<&]]><!--ignore--><file name=\"A.txt\" />");
        assert_eq!(doc.inner_xml(attr), "&quot;&amp;&lt;&gt;");
        assert_eq!(doc.outer_xml(attr), "name=\"&quot;&amp;&lt;&gt;\"");
        assert_eq!(doc.outer_xml(file), "<file name=\"A.txt\" />");
        assert_eq!(doc.outer_xml((0, None)), doc.outer_xml(root));
    }

    #[test]
    fn xpath_concat_filters_comma_separated_event_ids() {
        let doc = EmXmlDoc::parse("<r><event eventId='12'/><event eventId='1,2,3'/><event/></r>").unwrap();
        let found = doc.select("//event[contains(concat(',',@eventId,','), ',2,')]").unwrap();
        assert_eq!(found, doc.select("//event[2]").unwrap());
        assert_eq!(doc.select("//event[concat('x',concat(@eventId,position()))='x3']").unwrap(),
                   doc.select("//event[3]").unwrap());
        for expr in ["concat()", "concat(@eventId)", "concat('a',)", "concat(,'b')"] {
            assert!(doc.select(&format!("//event[{expr}]")).is_err());
        }
    }

    #[test]
    fn xpath_axes_predicates_and_union() {
        let doc = EmXmlDoc::parse(DOCUMENT).unwrap();
        let matching_items = |xpath| doc.select(xpath).unwrap().into_iter().map(|id| doc.inner_text(id)).collect::<Vec<_>>();
        assert_eq!(matching_items("/root//item[1]"), ["one8", "three"]);
        assert_eq!(matching_items("//item[last()]"), ["2", "5"]);
        assert_eq!(matching_items("/root/group[2]/item[position()>=2][position()!=2]"), ["5"]);
        assert_eq!(matching_items("//item[position()>1 and position()<=2 or position()<1]"), ["2", "5"]);
        assert_eq!(matching_items("//item[@code='ac']"), ["2"]);
        assert_eq!(matching_items("//item[@code!='ac']"), ["one8", "5"]);
        assert_eq!(matching_items("//item[value and value != '2'][value > 4]"), ["one8", "5"]);
        assert_eq!(matching_items("//item[value='5']"), ["5"]);
        assert_eq!(matching_items("//item[text()='one']"), ["one8"]);
        assert_eq!(matching_items("//item[.='three']"), ["three"]);
        assert_eq!(matching_items("//item[not(@code) or (contains(@code,'c') and starts-with(@code,'a'))]"), ["2", "three"]);
        assert_eq!(matching_items("//item[@code][2] | //item[value='8'] | //item[@code='ac']"), ["one8", "2"]);
        let item = first(&doc, "//item[@code='ab']");
        let attr = first(&doc, "//item[@code='ab']/@*");
        let value = first(&doc, "//item[@code='ab']/*");
        assert_eq!(doc.select_from("./value", item).unwrap(), [value]);
        assert_eq!(doc.select_from(".", attr).unwrap(), [attr]);
        assert_eq!(doc.select_from("..", attr).unwrap(), [item]);
        assert!(doc.select("..").unwrap().is_empty());
        assert_eq!(doc.select("//item[@code='ab']/value | //item[@code='ab']/@code | //item[@code='ab']").unwrap(), [item, attr, value]);
        for xpath in ["", "/root/", "///root", "//bogus::item", "//child::", "::item", "//child::@code", "//item[@code='x]", "//item[not(@code]", "//item[1][", "//item|"] {
            assert!(doc.select(xpath).is_err(), "{xpath}");
        }
    }

    #[test]
    fn mutations_keep_surviving_ids_and_check_match_count() {
        let mut doc = EmXmlDoc::parse("<root><item a='1' b='2'/><item/></root>").unwrap();
        let item = first(&doc, "/root/item[2]");
        let first_item = "/root/item[1]";
        assert_eq!(doc.set("//missing", true, 2, "<malformed").unwrap(), 0);
        assert_eq!(doc.set("//item", false, 2, "<malformed").unwrap(), 2);
        assert_eq!(doc.set("//item", true, 1, "<text&>").unwrap(), 2);
        assert_eq!(doc.inner_xml(item), "&lt;text&amp;&gt;");
        assert!(doc.set(first_item, true, 2, "<x>").is_err());
        assert!(doc.set(first_item, true, 2, "<?xml version='1.0'?><x/>").is_err());
        assert_eq!(doc.inner_xml(item), "&lt;text&amp;&gt;");
        assert_eq!(doc.set(first_item, true, 2, "<first/>one&amp;<![CDATA[two]]>").unwrap(), 1);
        assert_eq!(doc.inner_xml(first(&doc, first_item)), "<first />one&amp;<![CDATA[two]]>");
        assert_eq!(doc.set("/root/item[1]/@a", false, 0, "changed").unwrap(), 1);
        assert_eq!(doc.add_attribute("/root/item[1]/@b", false, 1, "a", "before").unwrap(), 1);
        assert_eq!(doc.add_attribute("/root/item[1]/@a", false, 2, "b", "after").unwrap(), 1);
        assert_eq!(doc.add_attribute(first_item, false, 0, "a", "updated").unwrap(), 1);
        let attrs = doc.select("/root/item[1]/@*").unwrap();
        assert_eq!(attrs.iter().map(|&attr| doc.outer_xml(attr)).collect::<Vec<_>>(), ["a=\"updated\"", "b=\"after\""]);
        assert!(doc.add_attribute("/root/item[1]/@a", false, 0, "x", "y").is_err());
        assert!(doc.remove_attribute(first_item, false).is_err());
        assert_eq!(doc.remove_attribute("/root/item/@*", true).unwrap(), 2);

        assert!(doc.add_node("/root", false, 1, "<bad/>", &[]).is_err());
        assert_eq!(doc.add_node(first_item, false, 1, "<before/>", &[]).unwrap(), 1);
        assert_eq!(doc.add_node(first_item, false, 2, "<after/>", &[]).unwrap(), 1);
        assert_eq!(first(&doc, "/root/item[2]"), item);
        assert_eq!(doc.add_node("/root/item[2]", false, 0, "<added/>", &[("name".into(), "A.txt".into())]).unwrap(), 1);
        assert_eq!(doc.inner_xml(item), "&lt;text&amp;&gt;<added name=\"A.txt\" />");
        assert_eq!(doc.replace_xpath("/root/before | /root/after", "<replacement/>", true).unwrap(), 2);
        assert_eq!(doc.remove_node("/root/replacement", true).unwrap(), 2);
        assert_eq!(doc.remove_node("/root/item[1] | /root/item[1]/first", true).unwrap(), 2);
        assert_eq!(first(&doc, "/root/item"), item);
        assert_eq!(doc.remove_node("/", true).unwrap(), 0);
        assert_eq!(doc.remove_node("/root", true).unwrap(), 0);
        assert!(doc.set("/", true, 2, "").is_err());
        assert!(doc.replace_root("<bad/><bad/>").is_err());
        assert_eq!(doc.replace_root("<new/>").unwrap(), 1);
        assert_eq!(doc.outer_xml((0, None)), "<new />");
        assert!(doc.node(item.0).is_none());

        let mut cr_doc = EmXmlDoc::parse("<r>a&#xD;b</r>").unwrap();
        let roundtrip = EmXmlDoc::parse(&cr_doc.outer_xml((0, None))).unwrap();
        assert_eq!(roundtrip.inner_text((0, None)), "a\rb");
        assert_eq!(cr_doc.set("/r", false, 1, "x\ry").unwrap(), 1);
        assert_eq!(EmXmlDoc::parse(&cr_doc.outer_xml((0, None))).unwrap().inner_text((0, None)), "x\ry");
    }

    #[test]
    fn validates_xml_and_allows_insertion_into_an_empty_document() {
        for xml in ["", "<x>", "<x></y>", "</x>", "<x/>tail", "<x/><x/>", "<x a='1' a='2'/>", "<x a='<bad'/>", "<x>&bad;</x>", "<x>&#0;</x>", "<x>\0</x>", "<x><!--bad--comment--></x>"] {
            assert!(EmXmlDoc::parse(xml).is_err(), "{xml:?}");
        }
        let mut doc = EmXmlDoc::new();
        assert_eq!(doc.add_node("/", false, 0, "<x/>", &[]).unwrap(), 1);
        assert!(doc.add_node("/", false, 0, "<y/>", &[]).is_err());
        assert_eq!(doc.outer_xml((0, None)), "<x />");
    }

    #[test]
    fn preserves_empty_vs_explicit_close_tags() {
        let doc = EmXmlDoc::parse("<r><div></div><div/></r>").unwrap();
        assert_eq!(doc.outer_xml((0, None)), "<r><div></div><div /></r>");

        // eraFL UIC_ADD pattern: <container name='a'><div></div></container> + attributes
        let mut uic = EmXmlDoc::parse("<layout><containers id='1'></containers></layout>").unwrap();
        assert_eq!(
            uic.add_node(
                "//containers[@id='1']",
                false,
                0,
                "<container name='main'><div></div></container>",
                &[],
            )
            .unwrap(),
            1
        );
        assert_eq!(
            uic.add_attribute(
                "//containers[@id='1']/container[@name='main']/div",
                false,
                0,
                "border",
                "0px",
            )
            .unwrap(),
            1
        );
        assert_eq!(
            uic.inner_xml(first(&uic, "//containers[@id='1']/container[@name='main']")),
            "<div border=\"0px\"></div>"
        );

        let mut mod_doc = EmXmlDoc::parse("<r><a/><b/><b>text</b><div><x/></div></r>").unwrap();
        assert_eq!(mod_doc.set("/r/a", false, 1, "").unwrap(), 1);
        assert_eq!(mod_doc.outer_xml(first(&mod_doc, "/r/a")), "<a></a>");
        assert_eq!(mod_doc.set("/r/b[1]", false, 2, "").unwrap(), 1);
        assert_eq!(mod_doc.outer_xml(first(&mod_doc, "/r/b[1]")), "<b />");
        assert_eq!(mod_doc.set("/r/b[2]", false, 2, "").unwrap(), 1);
        assert_eq!(mod_doc.outer_xml(first(&mod_doc, "/r/b[2]")), "<b></b>");
        assert_eq!(mod_doc.remove_node("/r/div/x", false).unwrap(), 1);
        assert_eq!(mod_doc.outer_xml(first(&mod_doc, "/r/div")), "<div></div>");
    }

    #[test]
    fn xpath_standard_axes_and_namespace_names() {
        // eraFL CC_MODIFIER pattern: descendant:: inside predicate
        let skills = EmXmlDoc::parse(
            "<root><defname id='1'><skill><modifier/></skill></defname><defname id='2'><modifier/></defname><defname id='3'><skill/></defname></root>",
        )
        .unwrap();
        let matched: Vec<_> = skills
            .select("//defname[descendant::modifier]/@id")
            .unwrap()
            .into_iter()
            .filter_map(|t| skills.node_value(t))
            .collect();
        assert_eq!(matched, ["1", "2"]);

        let tree = EmXmlDoc::parse(
            "<r><a x='1'><a1/>txt<!--c--><xs:element/></a><b y='2'><b1/><b2/></b><c/></r>",
        )
        .unwrap();
        let names = |ctx: XmlTarget, xpath: &str| -> Vec<String> {
            tree.select_from(xpath, ctx)
                .unwrap()
                .into_iter()
                .map(|t| tree.node_name(t))
                .collect()
        };
        let a = first(&tree, "/r/a");
        let x = first(&tree, "/r/a/@x");
        let b = first(&tree, "/r/b");
        let y = first(&tree, "/r/b/@y");
        let b2 = first(&tree, "/r/b/b2");

        assert_eq!(names(a, "child::*"), ["a1", "xs:element"]);
        assert_eq!(names(a, "child::comment()"), ["#comment"]);
        assert_eq!(names(a, "xs:element"), ["xs:element"]);
        assert_eq!(names(a, "attribute::*"), ["x"]);
        assert_eq!(names(a, "attribute::node()"), ["x"]);
        assert_eq!(names(a, "attribute::comment()"), Vec::<String>::new());
        assert_eq!(names(b, "descendant-or-self::*"), ["b", "b1", "b2"]);
        assert_eq!(names(b2, "parent::*"), ["b"]);
        assert_eq!(names(x, "parent::*"), ["a"]);
        assert_eq!(names(b2, "ancestor::*[1]"), ["b"]);
        assert_eq!(names(b2, "ancestor-or-self::*"), ["r", "b", "b2"]);
        assert_eq!(names(x, "self::node()"), ["x"]);
        assert_eq!(names(x, "self::*"), Vec::<String>::new());
        assert_eq!(names(a, "following-sibling::*"), ["b", "c"]);
        assert_eq!(names(b2, "preceding-sibling::*"), ["b1"]);
        assert_eq!(names(first(&tree, "/r/c"), "preceding-sibling::*[1]"), ["b"]);
        assert_eq!(names(x, "following::node()"), ["a1", "#text", "#comment", "xs:element", "b", "b1", "b2", "c"]);
        assert_eq!(names(b2, "preceding::*[1]"), ["b1"]);
        assert_eq!(names(b2, "preceding::*"), ["a", "a1", "xs:element", "b1"]);
        assert_eq!(names(x, "preceding::node()"), Vec::<String>::new());
        assert_eq!(names(y, "preceding::*[1]"), ["xs:element"]);
        assert_eq!(names(y, "preceding::*"), ["a", "a1", "xs:element"]);
    }

    #[test]
    fn byte_checks_match_the_char_rules() {
        let pieces = ["a", " ", "\t", "\n", "\r", "\u{0}", "\u{1f}", "\u{7f}", "あ", "\u{ff5e}", "\u{fffd}", "\u{fffe}",
            "\u{ffff}", "\u{10000}", "\u{10ffff}", "\u{e000}", "\u{d7ff}", "\u{efbf}", "\u{ef}", "ï¿", "-", ".", "0", ":", "_",
            "\u{b7}", "\u{300}", "\u{2040}", "\u{c0}", "\u{d7}"];
        let mut texts = Vec::new();
        for a in pieces {
            for b in pieces {
                texts.push(format!("{a}{b}"));
                for pad in [29, 30, 31, 32, 61] {
                    texts.push(format!("{}{a}{b}", "x".repeat(pad)));
                }
            }
        }
        for text in &texts {
            assert_eq!(all_xml_chars(text), text.chars().all(is_xml_char), "{text:?}");
            let mut chars = text.chars();
            let slow = chars.next().is_some_and(name_start) && chars.all(|ch| {
                name_start(ch) || matches!(ch, '-' | '.' | '0'..='9' | '\u{b7}' | '\u{300}'..='\u{36f}' | '\u{203f}'..='\u{2040}')
            });
            assert_eq!(check_name(text).is_ok(), slow, "{text:?}");
        }
        assert!(all_xml_chars("") && check_name("").is_err());
    }
}
