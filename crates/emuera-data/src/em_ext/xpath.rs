use super::xml::{EmXmlDoc, NodeId, NodeKind, XmlError, XmlTarget};
use std::collections::HashSet;

/// A parsed XPath expression for selecting nodes and attributes.
#[derive(Debug, Clone)]
pub struct XPathExpr {
    paths: Vec<Path>,
}

#[derive(Debug, Clone)]
struct Path {
    absolute: bool,
    steps: Vec<Step>,
}

#[derive(Debug, Clone)]
struct Step {
    descendants: bool,
    axis: Axis,
    test: NodeTest,
    predicates: Vec<Predicate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    Child,
    Descendant,
    DescendantOrSelf,
    Parent,
    Ancestor,
    AncestorOrSelf,
    Current,
    Attribute,
    FollowingSibling,
    PrecedingSibling,
    Following,
    Preceding,
}

#[derive(Debug, Clone)]
enum NodeTest {
    Name(String),
    Text,
    Comment,
    Any,
}

#[derive(Debug, Clone)]
enum Predicate {
    Truth(Operand),
    Compare(Operand, Comparison, Operand),
    And(Box<Self>, Box<Self>),
    Or(Box<Self>, Box<Self>),
    Not(Box<Self>),
    Contains(Operand, Operand),
    StartsWith(Operand, Operand),
}

#[derive(Debug, Clone)]
enum Operand {
    Path(XPathExpr),
    Concat(Vec<Operand>),
    String(String),
    Number(f64),
    Position,
    Last,
}

#[derive(Debug, Clone, Copy)]
enum Comparison {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

fn invalid(message: &str) -> XmlError {
    XmlError::new(format!("invalid XPath: {message}"))
}

impl XPathExpr {
    /// Parses a selection expression and its predicates.
    pub fn parse(input: &str) -> Result<Self, XmlError> {
        let paths = split_outside(input, "|", false)?
            .into_iter()
            .map(Path::parse)
            .collect::<Result<_, _>>()?;
        Ok(Self { paths })
    }

    /// Selects unique targets in document order.
    pub fn evaluate(&self, doc: &EmXmlDoc, context: XmlTarget) -> Vec<XmlTarget> {
        if doc.node(context.0).is_none() || context.1.is_some_and(|index| index >= doc.attrs(context.0).len()) {
            return Vec::new();
        }
        let selected: HashSet<_> = self.paths.iter()
            .flat_map(|path| path.evaluate(doc, context))
            .collect();
        if selected.len() <= 1 {
            return selected.into_iter().collect();
        }
        let mut result = Vec::with_capacity(selected.len());
        let mut stack = vec![0];
        while let Some(id) = stack.pop() {
            let target = (id, None);
            if selected.contains(&target) {
                result.push(target);
            }
            for index in 0..doc.attrs(id).len() {
                let target = (id, Some(index));
                if selected.contains(&target) {
                    result.push(target);
                }
            }
            stack.extend(doc.node(id).unwrap().children.iter().rev().copied());
        }
        result
    }
}

impl Path {
    fn parse(input: &str) -> Result<Self, XmlError> {
        let input = input.trim();
        let absolute = input.starts_with('/');
        if input == "/" {
            return Ok(Self { absolute, steps: Vec::new() });
        }
        let mut parts = split_outside(input, "/", false)?.into_iter();
        if absolute {
            parts.next();
        }
        let mut steps = Vec::new();
        let mut descendants = false;
        for part in parts {
            if part.is_empty() {
                if descendants {
                    return Err(invalid("consecutive empty path steps"));
                }
                descendants = true;
            } else {
                steps.push(Step::parse(part, descendants)?);
                descendants = false;
            }
        }
        if descendants || steps.is_empty() {
            return Err(invalid("missing path step"));
        }
        Ok(Self { absolute, steps })
    }

    fn evaluate(&self, doc: &EmXmlDoc, target: XmlTarget) -> Vec<XmlTarget> {
        let mut current = vec![if self.absolute { (0, None) } else { target }];
        for step in &self.steps {
            let mut seen = HashSet::new();
            current = current.into_iter().flat_map(|context| step.evaluate(doc, context))
                .filter(|target| seen.insert(*target)).collect();
        }
        current
    }
}

impl Axis {
    fn parse(name: &str) -> Result<Self, XmlError> {
        match name {
            "child" => Ok(Self::Child),
            "descendant" => Ok(Self::Descendant),
            "descendant-or-self" => Ok(Self::DescendantOrSelf),
            "parent" => Ok(Self::Parent),
            "ancestor" => Ok(Self::Ancestor),
            "ancestor-or-self" => Ok(Self::AncestorOrSelf),
            "self" => Ok(Self::Current),
            "attribute" => Ok(Self::Attribute),
            "following-sibling" => Ok(Self::FollowingSibling),
            "preceding-sibling" => Ok(Self::PrecedingSibling),
            "following" => Ok(Self::Following),
            "preceding" => Ok(Self::Preceding),
            _ => Err(invalid("unsupported XPath axis")),
        }
    }

    fn collect(self, doc: &EmXmlDoc, (id, attr): XmlTarget) -> Vec<XmlTarget> {
        let mut out = Vec::new();
        let node = doc.node(id).unwrap();
        match self {
            Self::Child => {
                if attr.is_none() {
                    out.extend(node.children.iter().map(|&child| (child, None)));
                }
            }
            Self::Descendant => {
                if attr.is_none() {
                    collect_strict_descendants(doc, id, &mut out);
                }
            }
            Self::DescendantOrSelf => {
                out.push((id, attr));
                if attr.is_none() {
                    collect_strict_descendants(doc, id, &mut out);
                }
            }
            Self::Parent => {
                if attr.is_some() {
                    out.push((id, None));
                } else if let Some(parent) = node.parent {
                    out.push((parent, None));
                }
            }
            Self::Ancestor => collect_ancestors(doc, id, attr.is_some(), &mut out),
            Self::AncestorOrSelf => {
                out.push((id, attr));
                collect_ancestors(doc, id, attr.is_some(), &mut out);
            }
            Self::Current => out.push((id, attr)),
            Self::Attribute => {
                if attr.is_none() {
                    out.extend((0..doc.attrs(id).len()).map(|index| (id, Some(index))));
                }
            }
            Self::FollowingSibling => {
                if attr.is_none()
                    && let Some(parent_id) = node.parent
                {
                    let siblings = &doc.node(parent_id).unwrap().children;
                    if let Some(pos) = siblings.iter().position(|&c| c == id) {
                        out.extend(siblings[pos + 1..].iter().map(|&c| (c, None)));
                    }
                }
            }
            Self::PrecedingSibling => {
                if attr.is_none()
                    && let Some(parent_id) = node.parent
                {
                    let siblings = &doc.node(parent_id).unwrap().children;
                    if let Some(pos) = siblings.iter().position(|&c| c == id) {
                        out.extend(siblings[..pos].iter().rev().map(|&c| (c, None)));
                    }
                }
            }
            Self::Following => {
                if attr.is_some() {
                    for &child in &node.children {
                        collect_preorder(doc, child, &mut out);
                    }
                }
                let mut cur = id;
                while let Some(parent_id) = doc.node(cur).and_then(|n| n.parent) {
                    let siblings = &doc.node(parent_id).unwrap().children;
                    if let Some(pos) = siblings.iter().position(|&c| c == cur) {
                        for &sib in &siblings[pos + 1..] {
                            collect_preorder(doc, sib, &mut out);
                        }
                    }
                    cur = parent_id;
                }
            }
            Self::Preceding => {
                let mut cur = id;
                while let Some(parent_id) = doc.node(cur).and_then(|n| n.parent) {
                    let siblings = &doc.node(parent_id).unwrap().children;
                    if let Some(pos) = siblings.iter().position(|&c| c == cur) {
                        for &sib in siblings[..pos].iter().rev() {
                            collect_reverse_preorder(doc, sib, &mut out);
                        }
                    }
                    cur = parent_id;
                }
            }
        }
        out
    }
}

fn collect_ancestors(doc: &EmXmlDoc, id: NodeId, include_owner: bool, out: &mut Vec<XmlTarget>) {
    let mut cur = if include_owner { Some(id) } else { doc.node(id).and_then(|n| n.parent) };
    while let Some(parent) = cur {
        out.push((parent, None));
        cur = doc.node(parent).and_then(|n| n.parent);
    }
}

fn collect_strict_descendants(doc: &EmXmlDoc, id: NodeId, out: &mut Vec<XmlTarget>) {
    if let Some(node) = doc.node(id) {
        let mut stack: Vec<NodeId> = node.children.iter().rev().copied().collect();
        while let Some(child) = stack.pop() {
            out.push((child, None));
            if let Some(child_node) = doc.node(child) {
                stack.extend(child_node.children.iter().rev().copied());
            }
        }
    }
}

fn collect_preorder(doc: &EmXmlDoc, root: NodeId, out: &mut Vec<XmlTarget>) {
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        out.push((id, None));
        if let Some(node) = doc.node(id) {
            stack.extend(node.children.iter().rev().copied());
        }
    }
}

fn collect_reverse_preorder(doc: &EmXmlDoc, root: NodeId, out: &mut Vec<XmlTarget>) {
    let mut stack = vec![(root, false)];
    while let Some((id, visited)) = stack.pop() {
        if visited {
            out.push((id, None));
        } else {
            stack.push((id, true));
            if let Some(node) = doc.node(id) {
                for &child in &node.children {
                    stack.push((child, false));
                }
            }
        }
    }
}

impl NodeTest {
    fn parse_name_or_kind(raw: &str, allow_kind_tests: bool) -> Result<Self, XmlError> {
        if allow_kind_tests {
            match raw {
                "text()" => return Ok(Self::Text),
                "comment()" => return Ok(Self::Comment),
                "node()" => return Ok(Self::Any),
                _ => {}
            }
        }
        if raw != "*" {
            super::xml::check_name(raw).map_err(|_| invalid("invalid node test"))?;
        }
        Ok(Self::Name(raw.to_owned()))
    }

    fn matches(&self, doc: &EmXmlDoc, (id, attr): XmlTarget, axis: Axis) -> bool {
        match self {
            Self::Any => true,
            Self::Text => attr.is_none()
                && matches!(doc.node(id).unwrap().kind, NodeKind::Text(_) | NodeKind::CData(_)),
            Self::Comment => attr.is_none()
                && matches!(doc.node(id).unwrap().kind, NodeKind::Comment(_)),
            Self::Name(name) if axis == Axis::Attribute => attr
                .and_then(|index| doc.attrs(id).get(index))
                .is_some_and(|(key, _)| name == "*" || name == key),
            Self::Name(name) => attr.is_none()
                && matches!(&doc.node(id).unwrap().kind, NodeKind::Element { name: tag, .. } if name == "*" || name == tag),
        }
    }
}

impl Step {
    fn parse(input: &str, descendants: bool) -> Result<Self, XmlError> {
        let (head_raw, mut suffix) = match input.find('[') {
            Some(idx) => (&input[..idx], input[idx..].trim()),
            None => (input, ""),
        };
        let head = head_raw.trim();
        let (axis, test) = match head {
            "." => (Axis::Current, NodeTest::Any),
            ".." => (Axis::Parent, NodeTest::Any),
            _ if head.contains("::") => {
                let (axis_str, rest) = head.split_once("::").unwrap();
                let axis = Axis::parse(axis_str.trim())?;
                let test_str = rest.trim();
                if test_str.is_empty() || test_str.starts_with('@') {
                    return Err(invalid("invalid node test"));
                }
                (axis, NodeTest::parse_name_or_kind(test_str, true)?)
            }
            _ if head.starts_with('@') => {
                (Axis::Attribute, NodeTest::parse_name_or_kind(head[1..].trim(), false)?)
            }
            _ => (Axis::Child, NodeTest::parse_name_or_kind(head, true)?),
        };
        let mut predicates = Vec::new();
        while !suffix.is_empty() {
            if !suffix.starts_with('[') {
                return Err(invalid("unexpected characters after node test"));
            }
            let end = matching_end(suffix, '[', ']')?;
            predicates.push(Predicate::parse(&suffix[1..end])?);
            suffix = suffix[end + 1..].trim();
        }
        Ok(Self { descendants, axis, test, predicates })
    }

    fn evaluate(&self, doc: &EmXmlDoc, context: XmlTarget) -> Vec<XmlTarget> {
        let mut result = Vec::new();
        let mut pending = vec![context];
        while let Some(target) = pending.pop() {
            result.extend(self.for_context(doc, target));
            if self.descendants && target.1.is_none() {
                pending.extend(doc.node(target.0).unwrap().children.iter().rev().map(|&child| (child, None)));
            }
        }
        result
    }

    fn for_context(&self, doc: &EmXmlDoc, target: XmlTarget) -> Vec<XmlTarget> {
        let mut candidates = self.axis.collect(doc, target);
        candidates.retain(|&candidate| self.test.matches(doc, candidate, self.axis));
        for predicate in &self.predicates {
            let count = candidates.len();
            let mut pos = 0;
            candidates.retain(|&target| {
                pos += 1;
                predicate.matches(doc, target, pos, count, true)
            });
        }
        candidates
    }
}

fn matching_end(text: &str, open: char, close: char) -> Result<usize, XmlError> {
    let mut quote = None;
    let mut depth = 0;
    for (index, ch) in text.char_indices() {
        if let Some(delimiter) = quote {
            if ch == delimiter {
                quote = None;
            }
        } else if matches!(ch, '\'' | '"') {
            quote = Some(ch);
        } else if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Ok(index);
            }
        }
    }
    Err(invalid("unclosed group"))
}

fn split_outside<'a>(text: &'a str, delimiter: &str, word: bool) -> Result<Vec<&'a str>, XmlError> {
    let mut stack = Vec::new();
    let mut quote = None;
    let mut chunks = Vec::new();
    let mut begin = 0;
    for (index, ch) in text.char_indices() {
        if index < begin {
            continue;
        }
        if let Some(open) = quote {
            if ch == open {
                quote = None;
            }
            continue;
        }
        if stack.is_empty() && text[index..].starts_with(delimiter) {
            let end = index + delimiter.len();
            let is_word_char = |ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | ':' | '@' | '/');
            if !word || (!text[begin..index].trim().is_empty() && !text[end..].trim().is_empty() && !text[..index].chars().next_back().is_some_and(is_word_char) &&
                !text[end..].chars().next().is_some_and(is_word_char)) {
                chunks.push(text[begin..index].trim());
                begin = end;
                continue;
            }
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '[' => stack.push(']'),
            '(' => stack.push(')'),
            ']' | ')' if stack.pop() != Some(ch) => return Err(invalid("unbalanced group")),
            _ => {}
        }
    }
    if quote.is_some() || !stack.is_empty() {
        return Err(invalid("unclosed quote or group"));
    }
    chunks.push(text[begin..].trim());
    Ok(chunks)
}

fn function<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let args = text.strip_prefix(name)?.trim_start();
    if args.starts_with('(') && matching_end(args, '(', ')').ok()? == args.len() - 1 {
        Some(&args[1..args.len() - 1])
    } else {
        None
    }
}

impl Predicate {
    fn parse(text: &str) -> Result<Self, XmlError> {
        let text = text.trim();
        if text.starts_with('(') && matching_end(text, '(', ')')? == text.len() - 1 {
            return Self::parse(&text[1..text.len() - 1]);
        }
        for op in ["or", "and"] {
            let mut parts = split_outside(text, op, true)?.into_iter();
            let first = parts.next().unwrap();
            if first == text {
                continue;
            }
            let mut predicate = Self::parse(first)?;
            for part in parts {
                let left = Box::new(predicate);
                let right = Box::new(Self::parse(part)?);
                predicate = if op == "or" { Self::Or(left, right) } else { Self::And(left, right) };
            }
            return Ok(predicate);
        }
        for (spelling, comparison) in [
            ("!=", Comparison::Ne), ("<=", Comparison::Le), (">=", Comparison::Ge), ("=", Comparison::Eq),
            ("<", Comparison::Lt), (">", Comparison::Gt),
        ] {
            let parts = split_outside(text, spelling, false)?;
            match parts.as_slice() {
                [_] => {}
                [left, right] => return Ok(Self::Compare(Operand::parse(left)?, comparison, Operand::parse(right)?)),
                _ => return Err(invalid("too many comparison operators")),
            }
        }
        if let Some(arg) = function(text, "not") {
            return Ok(Self::Not(Box::new(Self::parse(arg)?)));
        }
        for name in ["contains", "starts-with"] {
            if let Some(args) = function(text, name) {
                let parts = split_outside(args, ",", false)?;
                let [left, right] = parts.as_slice() else { return Err(invalid("expected two function arguments")); };
                let (left, right) = (Operand::parse(left)?, Operand::parse(right)?);
                return Ok(if name == "contains" { Self::Contains(left, right) } else { Self::StartsWith(left, right) });
            }
        }
        Ok(Self::Truth(Operand::parse(text)?))
    }

    fn matches(
        &self,
        doc: &EmXmlDoc,
        target: XmlTarget,
        position: usize,
        last: usize,
        positional: bool,
    ) -> bool {
        let eval = |operand: &Operand| operand.evaluate(doc, target, position, last);
        let matches = |predicate: &Self| predicate.matches(doc, target, position, last, false);
        match self {
            Self::Truth(operand) => match eval(operand) {
                Value::Nodes(nodes) => !nodes.is_empty(),
                Value::String(text) => !text.is_empty(),
                Value::Number(value) if positional => value == position as f64,
                Value::Number(value) => value != 0.0 && !value.is_nan(),
            },
            Self::Compare(left, op, right) => op.compare(&eval(left), &eval(right)),
            Self::And(left, right) => matches(left) && matches(right),
            Self::Or(left, right) => matches(left) || matches(right),
            Self::Not(predicate) => !matches(predicate),
            Self::Contains(left, right) => eval(left).string().contains(&eval(right).string()),
            Self::StartsWith(left, right) => eval(left).string().starts_with(&eval(right).string()),
        }
    }
}

#[derive(Debug)]
enum Value {
    Nodes(Vec<String>),
    String(String),
    Number(f64),
}

impl Value {
    fn string(self) -> String {
        match self {
            Self::String(text) => text,
            Self::Nodes(nodes) => nodes.into_iter().next().unwrap_or_default(),
            Self::Number(value) => value.to_string(),
        }
    }

    fn scalars(&self) -> Vec<Scalar<'_>> {
        match self {
            Self::Nodes(values) => values.iter().map(|value| Scalar::String(value)).collect(),
            Self::String(text) => vec![Scalar::String(text)],
            Self::Number(value) => vec![Scalar::Number(*value)],
        }
    }
}

#[derive(Clone, Copy)]
enum Scalar<'a> {
    String(&'a str),
    Number(f64),
}

impl Scalar<'_> {
    fn number(self) -> f64 {
        match self {
            Self::Number(value) => value,
            Self::String(text) => text.trim().parse().unwrap_or(f64::NAN),
        }
    }
}

impl Comparison {
    fn compare(self, left: &Value, right: &Value) -> bool {
        let right = right.scalars();
        left.scalars().into_iter().any(|left| right.iter().any(|&right| {
            if let (Scalar::String(left), Scalar::String(right)) = (left, right) {
                match self {
                    Self::Eq => return left == right,
                    Self::Ne => return left != right,
                    _ => {}
                }
            }
            let (left, right) = (left.number(), right.number());
            match self {
                Self::Eq => left == right,
                Self::Ne => left != right,
                Self::Lt => left < right,
                Self::Le => left <= right,
                Self::Gt => left > right,
                Self::Ge => left >= right,
            }
        }))
    }
}

impl Operand {
    fn parse(input: &str) -> Result<Self, XmlError> {
        if let Some(delimiter @ ('\'' | '"')) = input.chars().next() {
            let text = &input[1..];
            let text = text.strip_suffix(delimiter).filter(|text| !text.contains(delimiter))
                .ok_or_else(|| invalid("malformed string literal"))?;
            return Ok(Self::String(text.to_owned()));
        }
        if let Ok(number) = input.parse::<f64>() && number.is_finite() {
            return Ok(Self::Number(number));
        }
        if function(input, "position").is_some_and(|args| args.trim().is_empty()) {
            return Ok(Self::Position);
        }
        if function(input, "last").is_some_and(|args| args.trim().is_empty()) {
            return Ok(Self::Last);
        }
        if let Some(args) = function(input, "concat") {
            let parts = split_outside(args, ",", false)?;
            if parts.len() < 2 || parts.iter().any(|part| part.is_empty()) {
                return Err(invalid("concat expects at least two arguments"));
            }
            return Ok(Self::Concat(parts.into_iter().map(Self::parse).collect::<Result<_, _>>()?));
        }
        Ok(Self::Path(XPathExpr::parse(input)?))
    }

    fn evaluate(&self, doc: &EmXmlDoc, target: XmlTarget, position: usize, last: usize) -> Value {
        match self {
            Self::Path(path) => Value::Nodes(path.evaluate(doc, target).into_iter().map(|node| doc.inner_text(node)).collect()),
            Self::Concat(parts) => Value::String(parts.iter()
                .map(|part| part.evaluate(doc, target, position, last).string())
                .collect()),
            Self::String(text) => Value::String(text.clone()),
            Self::Number(number) => Value::Number(*number),
            Self::Position => Value::Number(position as f64),
            Self::Last => Value::Number(last as f64),
        }
    }
}
