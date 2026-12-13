use super::{ENTRY_LIMIT, Entry, FILE_LIMIT, OUTPUT_LIMIT, check_unix_type, stage_file};
use anyhow::{Context, Result, ensure};
use rars::{
    Archive, ArchiveReadOptions, ArchiveReader, AttrSource, ExtractionDecision,
    filename::{LegacyNameEncoding, decoded_name},
};
use std::{collections::HashMap, fs::File, io, path::Path};

struct Member {
    name: String,
    raw_name: Vec<u8>,
    size: u64,
    is_directory: bool,
}

pub(super) struct Rar {
    archive: Archive,
    members: Vec<Member>,
}

impl Rar {
    pub(super) fn open(file: File) -> Result<Self> {
        let mut options = ArchiveReadOptions::new();
        options.max_header_count = Some(ENTRY_LIMIT as u64 + 64);
        options.max_header_bytes = Some(8 * 1024 * 1024);
        let archive =
            ArchiveReader::read_reader_with_options(file, options).context("Read RAR directory")?;
        ensure!(
            !archive.is_volume(),
            "Model RAR must be a single-volume archive"
        );

        let mut members = Vec::new();
        for member in archive.members() {
            let is_unicode = member.name_is_unicode();
            let metadata = member.meta;
            ensure!(
                !metadata.is_encrypted,
                "Model RAR contains encrypted entries"
            );
            ensure!(
                !metadata.is_split_before && !metadata.is_split_after,
                "Model RAR contains a split entry"
            );
            ensure!(!metadata.is_redirection, "Model RAR contains a link");
            match metadata.attr_source() {
                AttrSource::Unix => check_unix_type(metadata.file_attr as u32)?,
                AttrSource::Dos => {
                    ensure!(
                        metadata.file_attr & 0x400 == 0,
                        "Model RAR contains a reparse point"
                    );
                }
                _ => {}
            }
            let raw_name = metadata.name;
            let name = match std::str::from_utf8(&raw_name) {
                Ok(name) => name.to_owned(),
                Err(_) => {
                    let decoded =
                        decoded_name(&raw_name, is_unicode, Some(LegacyNameEncoding::Cp437))?;
                    String::from_utf8(decoded.into_owned()).context("Invalid RAR entry name")?
                }
            };
            members.push(Member {
                name,
                raw_name,
                size: metadata.unpacked_size,
                is_directory: metadata.is_directory,
            });
        }
        Ok(Self { archive, members })
    }

    pub(super) fn len(&self) -> usize {
        self.members.len()
    }

    pub(super) fn describe_entry(&self, index: usize) -> (String, u64, bool) {
        let member = &self.members[index];
        (member.name.clone(), member.size, member.is_directory)
    }

    pub(super) fn stage(&self, root: &Path, entries: &[&Entry]) -> Result<()> {
        let mut remaining: HashMap<_, _> = entries
            .iter()
            .map(|&entry| (self.members[entry.index].raw_name.as_slice(), entry))
            .collect();
        let selected_bytes: u64 = entries.iter().map(|entry| entry.size).sum();
        let mut options = ArchiveReadOptions::new();
        options.max_member_output_bytes = Some(FILE_LIMIT);
        options.max_total_output_bytes = Some(selected_bytes);
        options.solid_skip_budget = Some(OUTPUT_LIMIT - selected_bytes);
        options.max_reader_workspace_bytes = Some(OUTPUT_LIMIT);
        options.rar50_dictionary_size_limit = Some(FILE_LIMIT);
        options.strict_member_sizes = true;
        self.archive
            .extract_with_control(options, |member| {
                if remaining.is_empty() {
                    return Ok(ExtractionDecision::Stop);
                }
                if member.meta.is_directory {
                    return Ok(ExtractionDecision::Skip);
                }
                let Some(entry) = remaining.remove(member.meta.name_bytes()) else {
                    return Ok(ExtractionDecision::Skip);
                };
                let output = stage_file(root, entry)
                    .map_err(|error| io::Error::other(format!("{error:#}")))?;
                Ok(ExtractionDecision::Extract(Box::new(output)))
            })
            .context("Read RAR model resources")?;
        ensure!(
            remaining.is_empty(),
            "A RAR model resource could not be extracted"
        );
        for entry in entries {
            ensure!(
                root.join(&entry.path).metadata()?.len() == entry.size,
                "Extracted model resource size differs from the archive directory"
            );
        }
        Ok(())
    }
}
