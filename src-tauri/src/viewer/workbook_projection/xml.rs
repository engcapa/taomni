//! Bounded UTF-8 XML only. Projected parts use exact default namespaces
//! and a single declared r:id prefix. Never resolve an entity externally.
use super::*;
use quick_xml::{Reader, escape::unescape, events::Event};

pub(super) struct Node {
    pub tag: String,
    pub attrs: BTreeMap<String, String>,
    pub children: Vec<Node>,
    pub text: Zeroizing<String>,
}
impl Node {
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs.get(key).map(String::as_str)
    }
    pub fn required(&self, key: &str) -> Result<&str> {
        self.attr(key).ok_or(Unsupported)
    }
    pub fn only_attrs(&self, allowed: &[&str]) -> Result<()> {
        ensure(self.attrs.keys().all(|a| allowed.contains(&a.as_str())))
    }
    pub fn one(&self, key: &str) -> Result<&Node> {
        let mut hits = self.children.iter().filter(|n| n.tag == key);
        let first = hits.next().ok_or(Unsupported)?;
        ensure(hits.next().is_none())?;
        Ok(first)
    }
    pub fn plain(&self) -> Result<&str> {
        ensure(self.children.is_empty())?;
        Ok(self.text.as_str())
    }
    pub fn container(&self) -> Result<()> {
        ensure(self.text.trim().is_empty())
    }
}

fn text(stack: &mut [Node], v: &str) -> Result<()> {
    if let Some(node) = stack.last_mut() {
        ensure(
            node.text.len() + v.len() <= 8192
                && !v
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')),
        )?;
        node.text.push_str(v);
    } else {
        ensure(v.trim().is_empty())?;
    }
    Ok(())
}

pub(super) fn tree(
    raw: &[u8],
    root_spec: Option<(&str, &str)>,
    live: &dyn Fn() -> bool,
) -> Result<Node> {
    ensure(raw.len() <= MAX_PART)?;
    let source = std::str::from_utf8(raw).map_err(|_| Unsupported)?;
    let mut reader = Reader::from_str(source);
    reader.config_mut().expand_empty_elements = true;
    let mut stack: Vec<Node> = vec![];
    let mut root = None;
    let mut count = 0;
    let mut events = 0;
    let mut declared = false;
    let mut rel_prefix = false;
    loop {
        events += 1;
        ensure(events <= 110_000 && (events % 64 != 1 || live()))?;
        match reader.read_event().map_err(|_| Unsupported)? {
            Event::Decl(decl) if !declared && count == 0 => {
                ensure(
                    decl.version().map_err(|_| Unsupported)?.as_ref() == b"1.0"
                        && decl
                            .encoding()
                            .transpose()
                            .map_err(|_| Unsupported)?
                            .is_none_or(|e| e.eq_ignore_ascii_case(b"UTF-8")),
                )?;
                declared = true;
            }
            Event::Start(tag) => {
                count += 1;
                ensure(stack.len() < 32 && count <= 32768 && root.is_none())?;
                let name = std::str::from_utf8(tag.name().as_ref())
                    .map_err(|_| Unsupported)?
                    .to_owned();
                ensure((1..=128).contains(&name.len()) && name.is_ascii())?;
                let mut attrs = BTreeMap::new();
                for a in tag.attributes() {
                    let a = a.map_err(|_| Unsupported)?;
                    let key = std::str::from_utf8(a.key.as_ref()).map_err(|_| Unsupported)?;
                    let value = std::str::from_utf8(a.value.as_ref()).map_err(|_| Unsupported)?;
                    ensure(
                        attrs.len() < 32
                            && key.len() <= 128
                            && key.is_ascii()
                            && value.len() <= 4096,
                    )?;
                    if root_spec.is_some()
                        && value.contains('&')
                        && !matches!(key, "name" | "formatCode")
                    {
                        return Err(Unsupported);
                    }
                    let value = unescape(value).map_err(|_| Unsupported)?.into_owned();
                    ensure(
                        !value.chars().any(char::is_control)
                            && attrs.insert(key.to_owned(), value).is_none(),
                    )?;
                }
                if let Some((expected, namespace)) = root_spec {
                    ensure(!name.contains(':'))?;
                    if stack.is_empty() {
                        ensure(
                            name == expected && attrs.remove("xmlns").as_deref() == Some(namespace),
                        )?;
                        if let Some(rel) = attrs.remove("xmlns:r") {
                            ensure(rel == REL)?;
                            rel_prefix = true;
                        }
                    }
                    ensure(attrs.keys().all(|k| {
                        k != "xmlns"
                            && (!k.contains(':') || k == "xml:space" || (rel_prefix && k == "r:id"))
                    }))?;
                }
                stack.push(Node {
                    tag: name,
                    attrs,
                    children: vec![],
                    text: Zeroizing::new(String::new()),
                });
            }
            Event::End(tag) => {
                let node = stack.pop().ok_or(Unsupported)?;
                ensure(tag.name().as_ref() == node.tag.as_bytes())?;
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else {
                    root = Some(node);
                }
            }
            Event::Text(value) => text(&mut stack, &value.decode().map_err(|_| Unsupported)?)?,
            Event::GeneralRef(reference) => {
                let value = reference.decode().map_err(|_| Unsupported)?;
                ensure(value.len() <= 12)?;
                let escaped = format!("&{value};");
                text(&mut stack, &unescape(&escaped).map_err(|_| Unsupported)?)?;
            }
            Event::Eof if stack.is_empty() && live() => return root.ok_or(Unsupported),
            _ => return Err(Unsupported),
        }
    }
}
