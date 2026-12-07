use super::{DtCell, DtColumnDef, DtColumnType, DtError, EmDataTable};
use crate::em_ext::xml::{EmXmlDoc, XmlTarget, escape_xml_text};
use std::collections::HashSet;
use std::fmt::Write;

const SCHEMA: &str = "http://www.w3.org/2001/XMLSchema";
const MSDATA: &str = "urn:schemas-microsoft-com:xml-msdata";

impl DtColumnType {
    fn xsd_type(self) -> &'static str {
        match self {
            Self::Int8 => "byte",
            Self::Int16 => "short",
            Self::Int32 => "int",
            Self::Int64 => "long",
            Self::Str => "string",
        }
    }

    fn from_xsd(value: &str) -> Option<Self> {
        match value.rsplit(':').next()? {
            "byte" => Some(Self::Int8),
            "short" => Some(Self::Int16),
            "int" => Some(Self::Int32),
            "long" => Some(Self::Int64),
            "string" => Some(Self::Str),
            _ => None,
        }
    }
}

fn attr_text(value: &str) -> String {
    escape_xml_text(value)
        .replace('"', "&quot;")
        .replace('\r', "&#xD;")
        .replace('\n', "&#xA;")
        .replace('\t', "&#x9;")
}

fn attr(doc: &EmXmlDoc, node: XmlTarget, name: &str) -> Option<String> {
    // Attribute ordering is reflected in node selectors. A relative XPath selects
    // by ownership without relying on the position of attributes in the schema.
    doc.attributes(node).find(|(key, _)| *key == name).map(|(_, value)| value.to_owned())
}

fn local_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn encode_name(name: &str) -> String {
    let mut encoded = String::new();
    for (index, ch) in name.char_indices() {
        let valid = ch.is_ascii_alphabetic()
            || (ch == '_' && decode_unit(&name.as_bytes()[index..]).is_none())
            || (index != 0 && (ch.is_ascii_digit() || matches!(ch, '-' | '.')));
        if valid {
            encoded.push(ch);
        } else if ch.len_utf16() == 1 {
            write!(encoded, "_x{:04X}_", u32::from(ch)).expect("writing to String");
        } else {
            write!(encoded, "_x{:08X}_", u32::from(ch)).expect("writing to String");
        }
    }
    encoded
}

fn decode_unit(bytes: &[u8]) -> Option<(u32, usize)> {
    if !bytes.starts_with(b"_x") && !bytes.starts_with(b"_X") {
        return None;
    }
    for end in [6, 10] {
        if let Some(b'_') = bytes.get(end)
            && let Ok(hex) = std::str::from_utf8(&bytes[2..end])
            && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
            && let Ok(value) = u32::from_str_radix(hex, 16)
            && value <= 0x10_FFFF
        {
            return Some((value, end + 1));
        }
    }
    None
}

fn decode_name(mut encoded: &str) -> String {
    let mut units = Vec::new();
    while let Some(ch) = encoded.chars().next() {
        if let Some((unit, length)) = decode_unit(encoded.as_bytes()) {
            if let Ok(unit) = u16::try_from(unit) {
                units.push(unit);
            } else if let Some(ch) = char::from_u32(unit) {
                units.extend(ch.encode_utf16(&mut [0; 2]).iter().copied());
            }
            encoded = &encoded[length..];
        } else {
            units.extend(ch.encode_utf16(&mut [0; 2]).iter().copied());
            encoded = &encoded[ch.len_utf8()..];
        }
    }
    String::from_utf16_lossy(&units)
}

fn value_text(value: &DtCell) -> Option<String> {
    match value {
        DtCell::Null => None,
        DtCell::Int(value) => Some(value.to_string()),
        DtCell::Str(value) => Some(value.clone()),
    }
}

fn parse_value(column: &DtColumnDef, value: String) -> Result<DtCell, DtError> {
    if column.col_type == DtColumnType::Str {
        return Ok(DtCell::Str(value));
    }
    value.trim().parse::<i64>()
        .ok()
        .filter(|&value| column.col_type.clamp_int(value) == value)
        .map(DtCell::Int)
        .ok_or_else(|| DtError::InvalidType(column.name.clone()))
}

impl EmDataTable {
    /// Writes an XSD and a .NET-compatible XML row document.
    pub fn to_xml_pair(&self) -> (String, String) {
        let table = if self.name.is_empty() {
            encode_name("Table1")
        } else {
            encode_name(&self.name)
        };
        let case_sensitive = self.case_sensitive;
        let mut schema = format!(
            "<xs:schema id=\"NewDataSet\" xmlns=\"\" xmlns:xs=\"{SCHEMA}\" xmlns:msdata=\"{MSDATA}\">\
             <xs:element name=\"NewDataSet\" msdata:IsDataSet=\"true\" msdata:MainDataTable=\"{table}\" msdata:UseCurrentLocale=\"true\">\
             <xs:complexType><xs:choice minOccurs=\"0\" maxOccurs=\"unbounded\">\
             <xs:element name=\"{table}\" msdata:CaseSensitive=\"{case_sensitive}\"><xs:complexType><xs:sequence>"
        );
        let encoded_cols: Vec<_> = self.columns.iter().map(|col| encode_name(&col.name)).collect();
        for (column, name) in self.columns.iter().zip(&encoded_cols) {
            write!(schema, "<xs:element name=\"{name}\" type=\"xs:{}\"", column.col_type.xsd_type())
                .expect("writing to String");
            if column.allow_null {
                schema.push_str(" minOccurs=\"0\"");
            }
            if let Some(value) = value_text(&column.default_value) {
                write!(schema, " default=\"{}\"", attr_text(&value)).expect("writing to String");
            }
            schema.push_str(" />");
        }
        schema.push_str("</xs:sequence></xs:complexType></xs:element></xs:choice></xs:complexType>");
        for (index, (column, name)) in self.columns.iter().zip(&encoded_cols).enumerate() {
            if column.unique {
                write!(schema, "<xs:unique name=\"Constraint{}\"><xs:selector xpath=\".//{table}\" /><xs:field xpath=\"{name}\" /></xs:unique>", index + 1).expect("writing to String");
            }
        }
        schema.push_str("</xs:element></xs:schema>");

        let mut data = String::from("<DocumentElement>");
        for row in &self.rows {
            write!(data, "<{table}>").expect("writing to String");
            for (cell, name) in row.iter().zip(&encoded_cols) {
                if let Some(value) = value_text(cell) {
                    if value.is_empty() {
                        write!(data, "<{name} />").expect("writing to String");
                        continue;
                    }
                    let space = if value.trim_matches([' ', '\t', '\r', '\n']).is_empty() {
                        " xml:space=\"preserve\""
                    } else {
                        ""
                    };
                    let value = escape_xml_text(&value).replace('\r', "&#xD;");
                    write!(data, "<{name}{space}>{value}</{name}>").expect("writing to String");
                }
            }
            write!(data, "</{table}>").expect("writing to String");
        }
        data.push_str("</DocumentElement>");
        (schema, data)
    }

    /// Imports an XSD and .NET XML row document and restores generated ID state.
    pub fn from_xml_pair(name: &str, schema_xml: &str, data_xml: &str) -> Result<Self, DtError> {
        let schema = parse(schema_xml)?;
        let data = parse(data_xml)?;
        let mut table = Self::new(name);
        let root = root(&schema, &["schema"])?;
        let candidates: Vec<_> = schema.select("//*").map_err(xml_error)?.into_iter()
            .filter(|&node| local_name(&schema.node_name(node)) == "element"
                && descendants_to_columns(&schema, node).is_some())
            .filter_map(|node| {
                let source = decode_name(&attr(&schema, node, "name")?);
                // Legacy saves of an unnamed table wrote `<xs:element name="">` (with no rows,
                // since an element cannot have an empty tag); accept it only for an unnamed table.
                (!source.is_empty() || name.is_empty()).then_some((node, source))
            })
            .collect();
        let (table_node, source_name) = candidates.iter().find(|(_, source)| source == name)
            .or(match candidates.as_slice() {
                [only] => Some(only),
                _ => None,
            })
            .ok_or_else(|| DtError::Xml(format!("missing XML schema for table {name}")))?;
        let table_node = *table_node;
        let column_nodes = descendants_to_columns(&schema, table_node)
            .ok_or_else(|| DtError::Xml("missing column declarations".to_owned()))?;
        table.case_sensitive = inherited_case_sensitivity(&schema, table_node, root);
        let unique_columns = read_unique_columns(&schema, source_name)?;
        let mut declared_id = false;
        for node in column_nodes {
            let column_name = attr(&schema, node, "name")
                .map(|name| decode_name(&name))
                .filter(|name| !name.is_empty())
                .ok_or_else(|| DtError::Xml("unnamed schema column".to_owned()))?;
            let col_type = attr(&schema, node, "type").as_deref().and_then(DtColumnType::from_xsd)
                .ok_or_else(|| DtError::InvalidType(column_name.clone()))?;
            if column_name.eq_ignore_ascii_case("id") {
                if declared_id || col_type != DtColumnType::Int64 {
                    return Err(DtError::InvalidType(column_name));
                }
                declared_id = true;
                continue;
            }
            if !table.add_column(&column_name, col_type)? {
                return Err(DtError::Constraint(format!("duplicate schema column {column_name}")));
            }
            let column = table.columns.last_mut().expect("column added");
            column.allow_null = attr(&schema, node, "minOccurs").as_deref() == Some("0")
                || attr(&schema, node, "nillable").as_deref().is_some_and(is_true);
            column.unique = unique_columns.contains(&column_name);
            if let Some(default) = attr(&schema, node, "default") {
                column.default_value = parse_value(column, default)?;
            }
        }
        if !declared_id {
            return Err(DtError::MissingColumn("id".to_owned()));
        }

        let data_root = self::root(&data, &["DocumentElement", "NewDataSet"])?;
        let mut ids = HashSet::new();
        for row_node in children(&data, data_root).filter(|&node| {
            decode_name(local_name(&data.node_name(node))) == *source_name
        }) {
            let mut row: Vec<DtCell> = table.columns.iter().map(|col| col.default_value.clone()).collect();
            let mut seen = HashSet::new();
            for node in children(&data, row_node) {
                let column_name = decode_name(local_name(&data.node_name(node)));
                let index = table.column_index(&column_name)?;
                if !seen.insert(index) {
                    return Err(DtError::Constraint(format!("duplicate row column {column_name}")));
                }
                if attr(&data, node, "xsi:nil").as_deref().is_some_and(is_true) {
                    row[index] = DtCell::Null;
                } else {
                    row[index] = parse_value(&table.columns[index], data.inner_text(node))?;
                }
            }
            let DtCell::Int(id) = row[0] else {
                return Err(DtError::MissingCell("id".to_owned()));
            };
            if !ids.insert(id) {
                return Err(DtError::Constraint(format!("duplicate row id {id}")));
            }
            table.validate_row_columns(&row, None, 1)?;
            table.last_id = table.last_id.max(id);
            table.rows.push(row);
        }
        Ok(table)
    }
}

fn xml_error(error: impl std::fmt::Display) -> DtError {
    DtError::Xml(error.to_string())
}

fn parse(source: &str) -> Result<EmXmlDoc, DtError> {
    EmXmlDoc::parse(source).map_err(xml_error)
}

fn root(doc: &EmXmlDoc, names: &[&str]) -> Result<XmlTarget, DtError> {
    let nodes = doc.select("/*").map_err(xml_error)?;
    nodes.into_iter().find(|&node| names.contains(&local_name(&doc.node_name(node))))
        .ok_or_else(|| DtError::Xml(format!("expected XML root {}", names.join(" or "))))
}

fn children(doc: &EmXmlDoc, node: XmlTarget) -> impl Iterator<Item = XmlTarget> + '_ {
    doc.element_children(node)
}

fn descendants_to_columns(doc: &EmXmlDoc, table: XmlTarget) -> Option<Vec<XmlTarget>> {
    let complex_type = children(doc, table).find(|&node| local_name(&doc.node_name(node)) == "complexType")?;
    let sequence = children(doc, complex_type).find(|&node| local_name(&doc.node_name(node)) == "sequence")?;
    Some(children(doc, sequence).filter(|&node| local_name(&doc.node_name(node)) == "element").collect())
}

fn inherited_case_sensitivity(doc: &EmXmlDoc, mut node: XmlTarget, root: XmlTarget) -> bool {
    loop {
        if let Some(value) = attr(doc, node, "msdata:CaseSensitive") {
            return is_true(&value);
        }
        if node == root {
            return true;
        }
        let Some(parent) = doc.parent(node) else { return true };
        node = parent;
    }
}

fn is_true(value: &str) -> bool {
    value == "1" || value.eq_ignore_ascii_case("true")
}

fn read_unique_columns(doc: &EmXmlDoc, table_name: &str) -> Result<HashSet<String>, DtError> {
    let mut unique = HashSet::new();
    for node in doc.select("//*").map_err(xml_error)? {
        if !matches!(local_name(&doc.node_name(node)), "unique" | "key") {
            continue;
        }
        let selector = children(doc, node).find(|&child| local_name(&doc.node_name(child)) == "selector");
        let Some(path) = selector.and_then(|child| attr(doc, child, "xpath")) else {
            continue;
        };
        if decode_name(local_name(path.rsplit('/').next().unwrap_or_default())) != table_name {
            continue;
        }
        let mut fields = children(doc, node).filter(|&child| local_name(&doc.node_name(child)) == "field");
        if let (Some(field), None) = (fields.next(), fields.next())
            && let Some(path) = attr(doc, field, "xpath")
        {
            unique.insert(decode_name(local_name(&path)));
        }
    }
    Ok(unique)
}
