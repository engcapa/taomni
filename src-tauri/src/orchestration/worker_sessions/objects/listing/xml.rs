//! Bounded, UTF-8 only ListObjectsV2 / List Blobs response parser.
//! Treat a successful HTTP status as untrusted until the whole document,
//! scope, page limits and cursor have been verified.
use super::super::{Provider, Target};
use super::{Batch, Entry, Failure, MAX_SIZE, PAGE, Pin, Query, allowed};
use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

use Failure::Failed;
type Result<T> = std::result::Result<T, Failure>;

struct Node {
    name: String,
    attrs: BTreeMap<String, String>,
    text: Zeroizing<String>,
    children: Vec<Node>,
}

impl Node {
    fn new(e: BytesStart<'_>, root: bool) -> Result<Self> {
        let read = |b: &[u8]| {
            std::str::from_utf8(b)
                .map(str::to_owned)
                .map_err(|_| Failed)
        };
        let name = read(e.name().as_ref())?;
        if name.is_empty()
            || name.len() > 96
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return Err(Failed);
        }
        let mut attrs = BTreeMap::new();
        for attr in e.attributes() {
            let a = attr.map_err(|_| Failed)?;
            if !root
                || attrs.len() >= 2
                || a.value.len() > 512
                || a.value.contains(&b'&')
                || attrs
                    .insert(read(a.key.as_ref())?, read(a.value.as_ref())?)
                    .is_some()
            {
                return Err(Failed);
            }
        }
        Ok(Self {
            name,
            attrs,
            text: Zeroizing::new(String::new()),
            children: Vec::new(),
        })
    }

    fn get(&self, name: &str) -> Result<Option<&Self>> {
        let mut matches = self.children.iter().filter(|c| c.name == name);
        let first = matches.next();
        if matches.next().is_some() {
            return Err(Failed);
        }
        Ok(first)
    }

    fn one(&self, name: &str) -> Result<&Self> {
        self.get(name)?.ok_or(Failed)
    }

    fn leaf(&self) -> Result<&str> {
        if !self.children.is_empty() {
            return Err(Failed);
        }
        Ok(self.text.as_str())
    }

    fn field(&self, name: &str) -> Result<&str> {
        self.one(name)?.leaf()
    }
    fn optional(&self, name: &str) -> Result<Option<&str>> {
        self.get(name)?.map(Self::leaf).transpose()
    }

    fn count(&self, name: &str) -> Result<u64> {
        let raw = self.field(name)?;
        let n = raw.parse::<u64>().map_err(|_| Failed)?;
        if n.to_string() != raw || n > MAX_SIZE {
            return Err(Failed);
        }
        Ok(n)
    }

    fn fields(&self, permitted: &[&str]) -> Result<()> {
        if !self.text.trim().is_empty()
            || self
                .children
                .iter()
                .any(|v| !permitted.contains(&v.name.as_str()))
        {
            return Err(Failed);
        }
        Ok(())
    }
}

fn tree(raw: &[u8]) -> Result<Node> {
    let data = std::str::from_utf8(raw).map_err(|_| Failed)?;
    let mut reader = Reader::from_str(data);
    reader.config_mut().expand_empty_elements = true;
    let mut root = None;
    let mut stack: Vec<Node> = Vec::new();
    let mut nodes = 0;
    let mut decl = false;
    loop {
        match reader.read_event().map_err(|_| Failed)? {
            Event::Decl(v) if !decl && nodes == 0 => {
                if v.version().map_err(|_| Failed)?.as_ref() != b"1.0"
                    || v.encoding()
                        .transpose()
                        .map_err(|_| Failed)?
                        .is_some_and(|e| !e.eq_ignore_ascii_case(b"utf-8"))
                {
                    return Err(Failed);
                }
                decl = true;
            }
            Event::Start(e) => {
                nodes += 1;
                if stack.len() >= 8 || root.is_some() || nodes > 2048 {
                    return Err(Failed);
                }
                stack.push(Node::new(e, stack.is_empty())?);
            }
            Event::Text(text) => {
                let text = std::str::from_utf8(text.as_ref()).map_err(|_| Failed)?;
                if text
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
                {
                    return Err(Failed);
                }
                if let Some(node) = stack.last_mut() {
                    if node.text.len() + text.len() > 8192 {
                        return Err(Failed);
                    }
                    node.text.push_str(text);
                } else if !text.trim().is_empty() {
                    return Err(Failed);
                }
            }
            // S3 services may escape the quotes around their ETag.
            // Only inert quote literals in that discarded field are accepted.
            Event::GeneralRef(entity)
                if matches!(&entity[..], b"quot" | b"#34" | b"#x22")
                    && stack
                        .last()
                        .is_some_and(|v| v.name == "ETag" && v.text.len() < 8192) =>
            {
                stack.last_mut().ok_or(Failed)?.text.push('"');
            }
            Event::End(e) => {
                let node = stack.pop().ok_or(Failed)?;
                if e.name().as_ref() != node.name.as_bytes()
                    || !node.children.is_empty() && !node.text.trim().is_empty()
                {
                    return Err(Failed);
                }
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else {
                    root = Some(node);
                }
            }
            Event::Eof if stack.is_empty() => return root.ok_or(Failed),
            // No DTD, comments, processing instructions, entity references,
            // aliases, CDATA or extra roots.
            _ => return Err(Failed),
        }
    }
}

fn marker(raw: Option<&str>) -> Result<Option<Zeroizing<String>>> {
    match raw {
        None | Some("") => Ok(None),
        Some(value)
            if value.len() <= 2048
                && value
                    .bytes()
                    .all(|c| c.is_ascii_graphic() && !b"<>&\"'".contains(&c)) =>
        {
            Ok(Some(Zeroizing::new(value.to_owned())))
        }
        _ => Err(Failed),
    }
}

fn decode(value: &str) -> Result<String> {
    // The S3 client explicitly requests encoding-type=url. Decode once.
    // A remaining percent, dot segment or slash outside the selected prefix
    // is not a supported key.
    let mut bytes = value.bytes();
    let mut decoded = Vec::new();
    while let Some(c) = bytes.next() {
        if c == b'%' {
            let mut digit = || {
                (bytes.next().ok_or(Failed)? as char)
                    .to_digit(16)
                    .ok_or(Failed)
            };
            decoded.push((digit()? * 16 + digit()?) as u8);
        } else {
            decoded.push(c);
        }
    }
    String::from_utf8(decoded).map_err(|_| Failed)
}

fn entry(pin: &Pin, name: &str, bytes: u64) -> Result<Entry> {
    let name = name
        .strip_prefix(&pin.prefix)
        .filter(|s| allowed(s))
        .ok_or(Failed)?;
    if pin.prefix.len() + name.len() > 512 {
        return Err(Failed);
    }
    Ok(Entry {
        name: name.into(),
        bytes,
    })
}

fn s3(root: Node, pin: &Pin, query: &Query<'_>) -> Result<Batch> {
    root.fields(&[
        "Name",
        "Prefix",
        "Marker",
        "MaxKeys",
        "KeyCount",
        "Contents",
        "IsTruncated",
        "ContinuationToken",
        "NextContinuationToken",
        "EncodingType",
        "Delimiter",
        "StartAfter",
    ])?;
    let xmlns = root.attrs.get("xmlns").map(String::as_str);
    if root.name != "ListBucketResult"
        || root.attrs.len() != usize::from(xmlns.is_some())
        || !(xmlns == Some("http://s3.amazonaws.com/doc/2006-03-01/")
            || (pin.provider == Provider::Minio && xmlns.is_none()))
        || root.field("Name")? != pin.bucket
        || root.field("EncodingType")? != "url"
        || decode(root.field("Prefix")?)? != pin.prefix
        || root.count("MaxKeys")? != query.limit as u64
        || root.optional("ContinuationToken")?.unwrap_or("") != query.marker.unwrap_or("")
        || root.optional("Marker")?.unwrap_or("") != ""
        || root.optional("Delimiter")?.unwrap_or("") != ""
        || root.optional("StartAfter")?.unwrap_or("") != ""
    {
        return Err(Failed);
    }
    let marker = marker(root.optional("NextContinuationToken")?)?;
    if root.field("IsTruncated")? != if marker.is_some() { "true" } else { "false" } {
        return Err(Failed);
    }
    let mut entries = Vec::new();
    for row in root.children.iter().filter(|v| v.name == "Contents") {
        if entries.len() >= query.limit {
            return Err(Failed);
        }
        row.fields(&[
            "Key",
            "LastModified",
            "ETag",
            "Size",
            "StorageClass",
            "ChecksumAlgorithm",
            "ChecksumType",
            "Owner",
            "RestoreStatus",
        ])?;
        entries.push(entry(pin, &decode(row.field("Key")?)?, row.count("Size")?)?);
    }
    if root.count("KeyCount")? != entries.len() as u64 {
        return Err(Failed);
    }
    Ok(Batch { entries, marker })
}

fn azure(root: Node, pin: &Pin, t: &Target, query: &Query<'_>) -> Result<Batch> {
    root.fields(&["Prefix", "Marker", "MaxResults", "Blobs", "NextMarker"])?;
    let origin = format!("{}/", pin.origin_url(t));
    if root.name != "EnumerationResults"
        || root.attrs.len() != 2
        || root.attrs.get("ServiceEndpoint") != Some(&origin)
        || root.attrs.get("ContainerName") != Some(&pin.bucket)
        || root.field("Prefix")? != pin.prefix
        || root.count("MaxResults")? != query.limit as u64
        || root.optional("Marker")?.unwrap_or("") != query.marker.unwrap_or("")
    {
        return Err(Failed);
    }
    let marker = marker(Some(root.field("NextMarker")?))?;
    let blobs = root.one("Blobs")?;
    blobs.fields(&["Blob"])?;
    if blobs.children.len() > query.limit {
        return Err(Failed);
    }
    let mut entries = Vec::new();
    for row in &blobs.children {
        row.fields(&["Name", "Properties"])?;
        let properties = row.one("Properties")?;
        if properties.field("BlobType")? != "BlockBlob" {
            return Err(Failed);
        }
        entries.push(entry(
            pin,
            row.field("Name")?,
            properties.count("Content-Length")?,
        )?);
    }
    Ok(Batch { entries, marker })
}

pub(in crate::orchestration::worker_sessions::objects) fn parse(
    raw: &[u8],
    t: &Target,
    query: &Query<'_>,
) -> Result<Batch> {
    let pin = t
        .object
        .as_ref()
        .filter(|p| p.valid(t) && p.list.is_some())
        .ok_or(Failed)?;
    if !(1..=PAGE).contains(&query.limit) || !query.valid(pin) || raw.len() > super::MAX_XML {
        return Err(Failed);
    }
    let root = tree(raw)?;
    let batch = match pin.provider {
        Provider::Azure => azure(root, pin, t, query)?,
        _ => s3(root, pin, query)?,
    };
    if !batch.entries.windows(2).all(|w| w[0].name < w[1].name)
        || batch
            .marker
            .as_deref()
            .is_some_and(|v| Some(v.as_str()) == query.marker)
    {
        return Err(Failed);
    }
    Ok(batch)
}
