use quick_xml::{NsReader, events::Event, name::ResolveResult};

const PROJECT_NAMESPACE: &[u8] = b"http://schemas.microsoft.com/project";

#[derive(Clone, Copy)]
pub(super) enum DocumentXml {
    Drawio,
    Project,
}

impl DocumentXml {
    /// The signed renderer validates document contents. The core identifies
    /// the file type and requires a complete XML document before publication.
    pub(super) fn verify(self, bytes: &[u8]) -> Result<(), String> {
        let invalid = match self {
            Self::Drawio => "read_only: Cannot verify the draw.io file envelope",
            Self::Project => "read_only: Cannot verify the Microsoft Project XML envelope",
        };
        if bytes.is_empty() || bytes.len() > super::MAX_DOCUMENT_BYTES as usize {
            return Err(invalid.into());
        }
        let xml = std::str::from_utf8(bytes).map_err(|_| invalid)?;
        let mut reader = NsReader::from_str(xml);
        let mut depth = 0usize;
        let mut root = false;
        loop {
            let (namespace, event) = reader.read_resolved_event().map_err(|_| invalid)?;
            match event {
                Event::Start(ref node) | Event::Empty(ref node) => {
                    if depth == 0 {
                        let recognized = match self {
                            Self::Drawio => {
                                matches!(node.name().as_ref(), b"mxfile" | b"mxGraphModel")
                            }
                            Self::Project => {
                                node.local_name().as_ref() == b"Project"
                                    && matches!(namespace, ResolveResult::Bound(ns) if ns.as_ref() == PROJECT_NAMESPACE)
                            }
                        };
                        if root || !recognized {
                            return Err(invalid.into());
                        }
                        root = true;
                    }
                    if matches!(event, Event::Start(_)) {
                        depth += 1;
                    }
                }
                Event::End(_) => depth = depth.checked_sub(1).ok_or(invalid)?,
                Event::Text(text) if depth == 0 && !text.iter().all(u8::is_ascii_whitespace) => {
                    return Err(invalid.into());
                }
                Event::DocType(_) => return Err(invalid.into()),
                Event::PI(_) if matches!(self, Self::Drawio) => return Err(invalid.into()),
                Event::CData(_) | Event::GeneralRef(_) if depth == 0 => return Err(invalid.into()),
                Event::Eof => {
                    return if root && depth == 0 {
                        Ok(())
                    } else {
                        Err(invalid.into())
                    };
                }
                _ => {}
            }
        }
    }
}
