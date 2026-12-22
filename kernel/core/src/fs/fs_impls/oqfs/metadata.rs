// SPDX-License-Identifier: MPL-2.0

//! The `metadata.yaml` file: a human-readable description of an OQueue.
//!
//! It is a regular file whose contents are regenerated on each read from the live export registry,
//! reporting the queue's path, exported type, and reachable type structures.

use core::{fmt, time::Duration};

use aster_util::printer::{VmPrinter, VmPrinterError};
use inherit_methods_macro::inherit_methods;
use ostd::orpc::{
    oqueue::{
        metadata::{self as type_metadata, Field, Shape, TypeMetadata},
        registry,
    },
    path::Path,
};

use super::{BLOCK_SIZE, Common, OQueueFs};
use crate::{
    fs::{
        file::{InodeMode, InodeType, StatusFlags, mkmod},
        vfs::{
            file_system::FileSystem,
            inode::{Extension, FileOps, Inode, Metadata},
            path::Dentry,
        },
    },
    prelude::*,
    process::{Gid, Uid},
};

/// The name of the metadata file inside each OQueue directory.
pub(super) const FILE_NAME: &str = "metadata.yaml";

/// The inode for a `metadata.yaml` file.
pub(super) struct MetadataInode {
    /// The OQueue path this file describes.
    path: Path,
    common: Common,
}

/// Creates a `metadata.yaml` inode for the OQueue at `path`.
pub(super) fn new_inode(fs: Weak<OQueueFs>, path: Path) -> Arc<dyn Inode> {
    let oqueue_fs = fs.upgrade().unwrap();
    let ino = oqueue_fs.alloc_id();
    // Root-only, like every other OQFS inode: `Metadata::new_file` always sets the owner to root,
    // so owner-only bits mean only root can read this. The whole filesystem is restricted, not
    // just the data files -- a world-readable `metadata.yaml` would let an unprivileged process
    // enumerate the message type of every exported OQueue.
    let metadata = Metadata::new_file(
        ino,
        mkmod!(u+r),
        BLOCK_SIZE,
        oqueue_fs.sb().container_dev_id,
    );
    let fs: Weak<dyn FileSystem> = fs;
    Arc::new(MetadataInode {
        path,
        common: Common::new(metadata, fs),
    })
}

impl MetadataInode {
    /// Renders the YAML description, skipping the first `offset` bytes for the current read.
    fn render(&self, offset: usize, writer: &mut VmWriter) -> Result<usize> {
        let path = self.path.to_string();
        let export = registry::lookup_export(&self.path);
        let type_name = export
            .as_ref()
            .map_or("<unregistered>", |export| export.type_name());
        let source_type_name = export
            .as_ref()
            .map_or(type_name, |export| export.source_type_name());
        let types = type_metadata::reachable(&[source_type_name, type_name]);

        let mut printer = VmPrinter::new_skip(writer, offset);
        writeln!(printer, "name: {}", YamlString(&path))?;
        writeln!(printer, "oqueues:")?;
        writeln!(printer, "  - {}", YamlString(&path))?;
        writeln!(printer, "type_name: {}", YamlString(type_name))?;
        if source_type_name != type_name {
            writeln!(
                printer,
                "source_type_name: {}",
                YamlString(source_type_name)
            )?;
        }
        writeln!(printer, "types:")?;
        for (name, description) in types {
            let key = YamlString(name);
            if let Some(description) = description.filter(|description| !is_empty(description)) {
                writeln!(printer, "  {key}:")?;
                render_type(&mut printer, description)?;
            } else {
                writeln!(printer, "  {key}: {{}}")?;
            }
        }
        Ok(printer.bytes_written())
    }
}

fn is_empty(description: &TypeMetadata) -> bool {
    description.docs.is_empty()
        && description.visibility.is_empty()
        && matches!(description.shape, Shape::Opaque)
        && description.default_projection.is_none()
        && description.aliases.is_empty()
}

/// A YAML double-quoted scalar with JSON-compatible escapes.
struct YamlString<'a>(&'a str);

impl fmt::Display for YamlString<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "\"")?;
        for character in self.0.chars() {
            match character {
                '\\' => write!(formatter, "\\\\")?,
                '"' => write!(formatter, "\\\"")?,
                '\n' => write!(formatter, "\\n")?,
                '\r' => write!(formatter, "\\r")?,
                '\t' => write!(formatter, "\\t")?,
                character if character.is_control() => {
                    write!(formatter, "\\u{:04x}", character as u32)?
                }
                character => write!(formatter, "{character}")?,
            }
        }
        write!(formatter, "\"")
    }
}

fn render_field(
    printer: &mut VmPrinter<'_, '_>,
    field: &Field,
    indent: &str,
) -> core::result::Result<(), VmPrinterError> {
    writeln!(printer, "{indent}{}:", YamlString(field.name))?;
    writeln!(printer, "{indent}  type: {}", YamlString(field.type_name))?;
    if !field.docs.is_empty() {
        writeln!(printer, "{indent}  docs: {}", YamlString(field.docs))?;
    }
    Ok(())
}

fn render_type(
    printer: &mut VmPrinter<'_, '_>,
    description: &TypeMetadata,
) -> core::result::Result<(), VmPrinterError> {
    if !description.docs.is_empty() {
        writeln!(printer, "    docs: {}", YamlString(description.docs))?;
    }
    if !description.visibility.is_empty() {
        writeln!(
            printer,
            "    visibility: {}",
            YamlString(description.visibility)
        )?;
    }
    if let Some(projection) = description.default_projection {
        writeln!(
            printer,
            "    default_projection: {}",
            YamlString(projection)
        )?;
    }
    match &description.shape {
        Shape::Fields(fields) => {
            if fields.is_empty() {
                writeln!(printer, "    fields: {{}}")?;
            } else {
                writeln!(printer, "    fields:")?;
            }
            for field in fields {
                render_field(printer, field, "      ")?;
            }
        }
        Shape::Cases(cases) => {
            if cases.is_empty() {
                writeln!(printer, "    cases: {{}}")?;
            } else {
                writeln!(printer, "    cases:")?;
            }
            for case in cases {
                let key = YamlString(case.name);
                if case.docs.is_empty() && case.fields.is_empty() {
                    writeln!(printer, "      {key}: {{}}")?;
                    continue;
                }
                writeln!(printer, "      {key}:")?;
                if !case.docs.is_empty() {
                    writeln!(printer, "        docs: {}", YamlString(case.docs))?;
                }
                if !case.fields.is_empty() {
                    writeln!(printer, "        fields:")?;
                    for field in &case.fields {
                        render_field(printer, field, "          ")?;
                    }
                }
            }
        }
        Shape::Opaque => {}
    }
    if !description.aliases.is_empty() {
        writeln!(printer, "    aliases:")?;
        for alias in &description.aliases {
            writeln!(printer, "      {}:", YamlString(alias.name))?;
            writeln!(printer, "        type: {}", YamlString(alias.target))?;
            if !alias.docs.is_empty() {
                writeln!(printer, "        docs: {}", YamlString(alias.docs))?;
            }
        }
    }
    Ok(())
}

impl FileOps for MetadataInode {
    fn read_at(
        &self,
        offset: usize,
        writer: &mut VmWriter,
        _status_flags: StatusFlags,
    ) -> Result<usize> {
        self.render(offset, writer)
    }

    fn write_at(
        &self,
        _offset: usize,
        _reader: &mut VmReader,
        _status_flags: StatusFlags,
    ) -> Result<usize> {
        Err(Error::new(Errno::EPERM))
    }
}

#[inherit_methods(from = "self.common")]
impl Inode for MetadataInode {
    fn size(&self) -> usize;
    fn metadata(&self) -> Result<Metadata>;
    fn extension(&self) -> &Extension;
    fn ino(&self) -> u64;
    fn mode(&self) -> Result<InodeMode>;
    fn set_mode(&self, _self_dentry: &Dentry, mode: InodeMode) -> Result<()>;
    fn owner(&self) -> Result<Uid>;
    fn set_owner(&self, _self_dentry: &Dentry, uid: Uid) -> Result<()>;
    fn group(&self) -> Result<Gid>;
    fn set_group(&self, _self_dentry: &Dentry, gid: Gid) -> Result<()>;
    fn atime(&self) -> Duration;
    fn set_atime(&self, _self_dentry: &Dentry, time: Duration);
    fn mtime(&self) -> Duration;
    fn set_mtime(&self, _self_dentry: &Dentry, time: Duration);
    fn ctime(&self) -> Duration;
    fn set_ctime(&self, _self_dentry: &Dentry, time: Duration);
    fn fs(&self) -> Arc<dyn FileSystem>;

    fn type_(&self) -> InodeType {
        InodeType::File
    }

    fn resize(&self, _self_dentry: &Dentry, _new_size: usize) -> Result<()> {
        Err(Error::new(Errno::EPERM))
    }
}

#[cfg(ktest)]
mod tests {
    use ostd::prelude::ktest;

    use super::*;

    #[ktest]
    fn yaml_string_escapes_quotes_and_control_characters() {
        assert_eq!(
            alloc::format!("{}", YamlString("quote: \"\\\n\t\u{1}é")),
            r#""quote: \"\\\n\t\u0001é""#,
        );
    }
}
