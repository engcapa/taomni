use super::codec::Cancellable;
use super::stage::{Publication, Source, Stage};
use super::{
    Entry, MAX_ARCHIVE, MAX_ENTRIES, Selection, invalid, safe_name, validate_member, visit_open,
};
use crate::viewer::paths::{absolute, file_name};
use rars::ReadCancellation;
use serde::{Deserialize, Serialize};
use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Format {
    Zip,
    #[serde(rename = "7z")]
    SevenZip,
}

impl Format {
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::SevenZip => "7z",
        }
    }

    pub(crate) fn matches(self, path: &Path) -> bool {
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case(self.extension()))
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Request {
    pub source: Option<String>,
    pub additions: Vec<String>,
    pub removals: Vec<Entry>,
    pub destination: String,
    pub format: Format,
}

impl Request {
    pub(super) fn destination(&self) -> Result<PathBuf, String> {
        let path = Path::new(&self.destination);
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| safe_name(name))
            .ok_or_else(|| invalid("Invalid archive name"))?;
        file_name(name)?;
        if !self.format.matches(path) {
            return Err(invalid("The output must use the selected archive format"));
        }
        let parent = path
            .parent()
            .and_then(Path::to_str)
            .ok_or_else(|| invalid("Missing archive destination directory"))?;
        let destination = absolute(parent)?.join(name);
        if destination.symlink_metadata().is_ok() {
            return Err(invalid("An item already exists at the archive destination"));
        }
        if self.additions.len().saturating_add(self.removals.len()) > MAX_ENTRIES {
            return Err(invalid("Too many proposed archive changes"));
        }
        if self.source.is_none() && (self.additions.is_empty() || !self.removals.is_empty()) {
            return Err(invalid("Choose at least one file for the new archive"));
        }
        Ok(destination)
    }
}

pub(super) struct Candidate {
    pub relative: String,
    pub publication: Publication,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Compressing,
    Verifying,
}

/// Build and read back a private candidate before handing it to the job's publisher.
pub(super) fn build_candidate(
    request: &Request,
    stage: &Stage,
    name: &str,
    cancel: &ReadCancellation,
    mut advance: impl FnMut(Phase, Option<&str>, u64) -> Result<(), String>,
) -> Result<Candidate, String> {
    let candidate = format!("candidate.{}", request.format.extension());
    let output = stage.create_candidate(&candidate)?;
    let mut build = Build {
        output: Writer::new(request.format, output)?,
        entries: BTreeMap::new(),
        total: 0,
        cancel,
    };
    let source = match request.source.as_deref() {
        Some(path) => {
            Some(build.copy_from(path, request.format, &request.removals, &mut advance)?)
        }
        None => None,
    };
    for path in &request.additions {
        check_cancel(cancel)?;
        let (source, mut file) = open_source(path, cancel)?;
        let name = Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid("Invalid input file name"))?;
        if build.append(name, source.size(), false, &mut file, &mut advance)? != source.sha256() {
            return Err(invalid("A selected file changed during compression"));
        }
    }
    let Build {
        output,
        entries,
        total,
        ..
    } = build;
    output.finish()?.sync_all().map_err(invalid)?;
    advance(Phase::Verifying, None, total)?;
    let file = stage.open_candidate(&candidate)?;
    let length = file.metadata().map_err(invalid)?.len();
    let mut verification = entries;
    visit_open(
        &candidate,
        file,
        length,
        Selection::All,
        cancel,
        |entry, reader| {
            let key = entry.name.to_lowercase();
            let Some(expected) = verification.remove(&key) else {
                return Err(invalid("Unexpected archive member"));
            };
            if expected.name != entry.name
                || expected.directory != entry.directory
                || expected.size != entry.size
                || expected.sha256
                    != <[u8; 32]>::from(Sha256::digest(read_contents(reader, entry.size, cancel)?))
            {
                return Err(invalid(
                    "Archive read-back did not match the selected members",
                ));
            }
            Ok(())
        },
    )?;
    if !verification.is_empty() {
        return Err(invalid("The candidate is missing an archive member"));
    }
    if let Some((path, earlier)) = request.source.as_deref().zip(source)
        && open_source(path, cancel)?.0 != earlier
    {
        return Err(invalid("The source archive changed during compression"));
    }
    check_cancel(cancel)?;
    Ok(Candidate {
        publication: stage.prepare(&candidate, name)?,
        relative: candidate,
        bytes: total,
    })
}

struct Member {
    name: String,
    directory: bool,
    size: u64,
    sha256: [u8; 32],
}

struct Build<'a> {
    output: Writer,
    entries: BTreeMap<String, Member>,
    total: u64,
    cancel: &'a ReadCancellation,
}

impl Build<'_> {
    fn copy_from(
        &mut self,
        path: &str,
        format: Format,
        removals: &[Entry],
        advance: &mut impl FnMut(Phase, Option<&str>, u64) -> Result<(), String>,
    ) -> Result<Source, String> {
        if !format.matches(Path::new(path)) {
            return Err(invalid(
                "Only ZIP and 7z can be changed as a copy of the same format",
            ));
        }
        let (source, input) = open_source(path, self.cancel)?;
        let entries = visit_open(
            path,
            input.try_clone().map_err(invalid)?,
            source.size(),
            Selection::List,
            self.cancel,
            |_, _| Ok(()),
        )?;
        let mut input = input;
        input.seek(SeekFrom::Start(0)).map_err(invalid)?;
        for requested in removals {
            if entries.get(requested.index) != Some(requested) {
                return Err(invalid("Archive changed. Reload before removing a member"));
            }
        }
        visit_open(
            path,
            input,
            source.size(),
            Selection::All,
            self.cancel,
            |entry, reader| {
                if !removals.iter().any(|removed| {
                    removed.index == entry.index
                        || (removed.directory
                            && entry
                                .name
                                .strip_prefix(&removed.name)
                                .is_some_and(|path| path.starts_with('/')))
                }) {
                    self.append(&entry.name, entry.size, entry.directory, reader, advance)?;
                }
                Ok(())
            },
        )?;
        Ok(source)
    }

    fn append(
        &mut self,
        name: &str,
        size: u64,
        directory: bool,
        reader: &mut dyn Read,
        advance: &mut impl FnMut(Phase, Option<&str>, u64) -> Result<(), String>,
    ) -> Result<[u8; 32], String> {
        check_cancel(self.cancel)?;
        validate_member(name, size, &mut self.total)?;
        if self.entries.len() >= MAX_ENTRIES || (directory && size != 0) {
            return Err(invalid("Too many or invalid archive members"));
        }
        let key = name.to_lowercase();
        let ancestors_collide = key.match_indices('/').any(|(offset, _)| {
            self.entries
                .get(&key[..offset])
                .is_some_and(|entry| !entry.directory)
        });
        let child_prefix = format!("{key}/");
        let children_collide = !directory
            && self
                .entries
                .range(child_prefix.clone()..)
                .next()
                .is_some_and(|(name, _)| name.starts_with(&child_prefix));
        if self.entries.contains_key(&key) || ancestors_collide || children_collide {
            return Err(invalid(
                "Archive contains a duplicate or conflicting member name",
            ));
        }
        advance(Phase::Compressing, Some(name), self.total - size)?;
        let contents = read_contents(reader, size, self.cancel)?;
        let sha256 = Sha256::digest(&contents).into();
        self.output
            .append(name, directory, &contents, self.cancel)?;
        self.entries.insert(
            key,
            Member {
                name: name.to_string(),
                directory,
                size,
                sha256,
            },
        );
        Ok(sha256)
    }
}

fn check_cancel(cancel: &ReadCancellation) -> Result<(), String> {
    if cancel.is_cancelled() {
        return Err(invalid("Archive compression cancelled"));
    }
    Ok(())
}

fn open_source(path: &str, cancel: &ReadCancellation) -> Result<(Source, File), String> {
    let opened = Source::open(path, cancel)?;
    if !opened.0.matches_path(path) {
        return Err(invalid(
            "A selected archive source was redirected after selection",
        ));
    }
    Ok(opened)
}

fn read_contents(
    reader: &mut dyn Read,
    size: u64,
    cancel: &ReadCancellation,
) -> Result<Vec<u8>, String> {
    let mut contents = Vec::with_capacity(size as usize);
    let mut bounded = Cancellable::new(reader, cancel).take(size + 1);
    bounded.read_to_end(&mut contents).map_err(invalid)?;
    if contents.len() as u64 != size {
        return Err(invalid("File size differs from the selected member"));
    }
    Ok(contents)
}

enum Writer {
    Zip(ZipWriter<BoundedFile>),
    SevenZip(ArchiveWriter<BoundedFile>),
}

impl Writer {
    fn new(format: Format, file: File) -> Result<Self, String> {
        let file = BoundedFile { file, position: 0 };
        match format {
            Format::Zip => Ok(Self::Zip(ZipWriter::new(file))),
            Format::SevenZip => ArchiveWriter::new(file)
                .map(Self::SevenZip)
                .map_err(invalid),
        }
    }

    fn append(
        &mut self,
        name: &str,
        directory: bool,
        bytes: &[u8],
        cancel: &ReadCancellation,
    ) -> Result<(), String> {
        let mut reader = Cancellable::new(bytes, cancel);
        match self {
            Self::Zip(writer) => {
                let options = SimpleFileOptions::default();
                if directory {
                    return writer
                        .add_directory(format!("{name}/"), options)
                        .map_err(invalid);
                }
                writer
                    .start_file(
                        name,
                        options.compression_method(CompressionMethod::Deflated),
                    )
                    .map_err(invalid)?;
                io::copy(&mut reader, writer).map_err(invalid)?;
            }
            Self::SevenZip(writer) => {
                let entry = ArchiveEntry {
                    name: name.to_string(),
                    is_directory: directory,
                    ..Default::default()
                };
                writer
                    .push_archive_entry(entry, (!directory).then_some(reader))
                    .map_err(invalid)?;
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<File, String> {
        match self {
            Self::Zip(writer) => writer.finish().map_err(invalid),
            Self::SevenZip(writer) => writer.finish().map_err(invalid),
        }
        .map(|bounded| bounded.file)
    }
}

struct BoundedFile {
    file: File,
    position: u64,
}

impl Write for BoundedFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.position.saturating_add(bytes.len() as u64) > MAX_ARCHIVE {
            return Err(io::Error::other("Archive output exceeds 64 MiB"));
        }
        let written = self.file.write(bytes)?;
        self.position += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Seek for BoundedFile {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.position = self.file.seek(position)?;
        Ok(self.position)
    }
}

#[cfg(test)]
mod tests;
