//! Safe file copy and cross-device move (pure Rust replacement for `plume-transfer.c`).

use gtk::{gio, glib, prelude::*};
use std::{fs, os::unix::fs::DirBuilderExt, path::Path};

const ATTRIBUTES: &str = "standard::type,standard::symlink-target,id::file,etag::value,unix::mode";

struct Copied {
    source: gio::File,
    target: gio::File,
    source_id: Option<String>,
    target_id: Option<String>,
    source_etag: Option<String>,
    target_etag: Option<String>,
    source_link: Option<String>,
    target_link: Option<String>,
    kind: gio::FileType,
}

fn check_parent(source: &gio::File, parent: &gio::File) -> Result<(), glib::Error> {
    if source.is_native() && parent.is_native() {
        let Some(src_path) = source.path() else {
            return Err(glib::Error::new(
                gio::IOErrorEnum::InvalidArgument,
                "Нельзя поместить папку внутрь неё самой.",
            ));
        };
        let Some(dst_path) = parent.path() else {
            return Err(glib::Error::new(
                gio::IOErrorEnum::InvalidArgument,
                "Нельзя поместить папку внутрь неё самой.",
            ));
        };
        let src = fs::canonicalize(&src_path).map_err(io_to_glib)?;
        let dest = fs::canonicalize(&dst_path).map_err(io_to_glib)?;
        let root = gio::File::for_path(src);
        let dir = gio::File::for_path(dest);
        if !root.equal(&dir) && !dir.has_prefix(&root) {
            return Ok(());
        }
    } else if !source.equal(parent) && !parent.has_prefix(source) {
        return Ok(());
    }
    Err(glib::Error::new(
        gio::IOErrorEnum::InvalidArgument,
        "Нельзя поместить папку внутрь неё самой.",
    ))
}

fn io_to_glib(err: std::io::Error) -> glib::Error {
    let code = err.raw_os_error().unwrap_or(0);
    let enum_val: gio::IOErrorEnum =
        unsafe { glib::translate::from_glib(gio::ffi::g_io_error_from_errno(code)) };
    glib::Error::new(enum_val, &err.to_string())
}

pub fn sync_path(path: &Path) -> Result<(), glib::Error> {
    let meta = fs::symlink_metadata(path).map_err(io_to_glib)?;
    if meta.file_type().is_file() {
        let file = fs::File::open(path).map_err(io_to_glib)?;
        match file.sync_all() {
            Ok(()) => {}
            Err(err) if matches!(err.raw_os_error(), Some(22 | 30 | 95 | 9)) => {}
            Err(err) => return Err(io_to_glib(err)),
        }
    } else if meta.file_type().is_dir() {
        sync_dir(path)?;
    }
    Ok(())
}

pub fn sync_dir(path: &Path) -> Result<(), glib::Error> {
    let dir = match fs::File::open(path) {
        Ok(dir) => dir,
        Err(err) => {
            if matches!(err.raw_os_error(), Some(22 | 30 | 95 | 9)) {
                return Ok(());
            }
            return Err(io_to_glib(err));
        }
    };
    match dir.sync_all() {
        Ok(()) => Ok(()),
        Err(err) if matches!(err.raw_os_error(), Some(22 | 30 | 95 | 9)) => Ok(()),
        Err(err) => Err(io_to_glib(err)),
    }
}

fn copy_file<F: FnMut(i64, i64)>(
    source: &gio::File,
    target: &gio::File,
    cancel: &gio::Cancellable,
    progress: &mut F,
) -> Result<(), glib::Error> {
    if !target.is_native() {
        return source.copy(
            target,
            gio::FileCopyFlags::NOFOLLOW_SYMLINKS,
            Some(cancel),
            Some(progress),
        );
    }

    let parent = target.parent().ok_or_else(|| {
        glib::Error::new(
            gio::IOErrorEnum::InvalidArgument,
            "Некорректная папка назначения.",
        )
    })?;
    let name = format!(".plume-transfer-{}", glib::uuid_string_random());
    let tmp = parent.child(name);
    if let Err(err) = source.copy(
        &tmp,
        gio::FileCopyFlags::NOFOLLOW_SYMLINKS,
        Some(cancel),
        Some(progress),
    ) {
        if !err.matches(gio::IOErrorEnum::Exists) {
            let _ = tmp.delete(gio::Cancellable::NONE);
        }
        return Err(err);
    }
    if let Some(tmp_path) = tmp.path()
        && let Err(err) = sync_path(&tmp_path)
    {
        let _ = tmp.delete(gio::Cancellable::NONE);
        return Err(err);
    }
    if let Err(err) = tmp.move_(
        target,
        gio::FileCopyFlags::NOFOLLOW_SYMLINKS | gio::FileCopyFlags::NO_FALLBACK_FOR_MOVE,
        Some(cancel),
        None,
    ) {
        let _ = tmp.delete(gio::Cancellable::NONE);
        return Err(err);
    }
    if let Some(parent_path) = parent.path() {
        sync_dir(&parent_path)?;
    }
    Ok(())
}

fn remove_dir_force(path: &Path) {
    if fs::remove_dir_all(path).is_ok() {
        return;
    }
    fn chmod_dirs(dir: &Path) {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::symlink_metadata(dir)
            && meta.is_dir()
        {
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    chmod_dirs(&entry.path());
                }
            }
        }
    }
    chmod_dirs(path);
    let _ = fs::remove_dir_all(path);
}

fn copy_tree<F: FnMut(i64, i64)>(
    copied: &mut Option<Vec<Copied>>,
    source: &gio::File,
    target: &gio::File,
    info: &gio::FileInfo,
    cancel: &gio::Cancellable,
    progress: &mut F,
) -> Result<(), glib::Error> {
    cancel.set_error_if_cancelled()?;
    let ftype = info.file_type();
    if ftype == gio::FileType::Directory {
        let files = source.enumerate_children(
            &format!("standard::name,{ATTRIBUTES}"),
            gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
            Some(cancel),
        )?;
        let native_path = if target.is_native() {
            let path = target.path().ok_or_else(|| {
                glib::Error::new(
                    gio::IOErrorEnum::InvalidArgument,
                    "Некорректная папка назначения.",
                )
            })?;
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&path)
                .map_err(io_to_glib)?;
            Some(path)
        } else {
            target.make_directory(Some(cancel))?;
            None
        };
        let copy_children = (|| -> Result<(), glib::Error> {
            while let Some(child) = files.next_file(Some(cancel))? {
                let from = files.child(&child);
                let to = target.child(child.name());
                copy_tree(copied, &from, &to, &child, cancel, progress)?;
            }
            if let (false, Some(err)) = files.close(Some(cancel)) {
                return Err(err);
            }
            if let Err(err) = source.copy_attributes(
                target,
                gio::FileCopyFlags::NOFOLLOW_SYMLINKS,
                Some(cancel),
            ) && !err.matches(gio::IOErrorEnum::NotSupported)
            {
                return Err(err);
            }
            if let Some(ref path) = native_path {
                sync_dir(path)?;
            }
            Ok(())
        })();
        if let Err(err) = copy_children {
            if let Some(ref path) = native_path {
                remove_dir_force(path);
            } else {
                let _ = target.delete(gio::Cancellable::NONE);
            }
            return Err(err);
        }
    } else if ftype == gio::FileType::Regular || ftype == gio::FileType::SymbolicLink {
        copy_file(source, target, cancel, progress)?;
    } else {
        return Err(glib::Error::new(
            gio::IOErrorEnum::NotSupported,
            "Копирование специальных файлов не поддерживается.",
        ));
    }

    if let Some(list) = copied.as_mut() {
        let dest = target.query_info(
            ATTRIBUTES,
            gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
            Some(cancel),
        )?;
        list.push(Copied {
            source: source.clone(),
            target: target.clone(),
            source_id: info.attribute_string("id::file").map(Into::into),
            target_id: dest.attribute_string("id::file").map(Into::into),
            source_etag: info.etag().map(Into::into),
            target_etag: dest.etag().map(Into::into),
            source_link: (ftype == gio::FileType::SymbolicLink)
                .then(|| info.symlink_target().map(|p| p.to_string_lossy().into_owned()))
                .flatten(),
            target_link: (ftype == gio::FileType::SymbolicLink)
                .then(|| dest.symlink_target().map(|p| p.to_string_lossy().into_owned()))
                .flatten(),
            kind: ftype,
        });
    }
    Ok(())
}

fn unchanged(
    file: &gio::File,
    id: Option<&str>,
    etag: Option<&str>,
    symlink_target: Option<&str>,
    kind: gio::FileType,
    cancel: &gio::Cancellable,
) -> Result<(), glib::Error> {
    let now = file.query_info(
        ATTRIBUTES,
        gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
        Some(cancel),
    )?;
    let now_id = now.attribute_string("id::file");
    let now_etag = now.etag();
    let same_id = id.is_some() && id == now_id.as_deref();
    let ok = same_id
        && match kind {
            gio::FileType::Directory => now.file_type() == gio::FileType::Directory,
            gio::FileType::SymbolicLink => {
                let now_link = now
                    .symlink_target()
                    .map(|p| p.to_string_lossy().into_owned());
                now.file_type() == gio::FileType::SymbolicLink
                    && symlink_target.is_some()
                    && symlink_target == now_link.as_deref()
            }
            _ => etag.is_some() && etag == now_etag.as_deref(),
        };
    if ok {
        return Ok(());
    }
    let name = file.parse_name();
    Err(glib::Error::new(
        gio::IOErrorEnum::WrongEtag,
        &format!("Не удалось подтвердить, что «{name}» не изменился. Перемещение остановлено."),
    ))
}

pub fn transfer_file<F: FnMut(i64, i64)>(
    source: &gio::File,
    destination: &gio::File,
    is_move: bool,
    cancel: &gio::Cancellable,
    mut progress: F,
) -> Result<(), glib::Error> {
    let info = source.query_info(
        ATTRIBUTES,
        gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
        Some(cancel),
    )?;
    let parent = destination.parent().ok_or_else(|| {
        glib::Error::new(
            gio::IOErrorEnum::InvalidArgument,
            "Некорректная папка назначения.",
        )
    })?;
    if info.file_type() == gio::FileType::Directory {
        check_parent(source, &parent)?;
    }
    if is_move {
        match source.move_(
            destination,
            gio::FileCopyFlags::NOFOLLOW_SYMLINKS | gio::FileCopyFlags::NO_FALLBACK_FOR_MOVE,
            Some(cancel),
            Some(&mut progress),
        ) {
            Ok(()) => return Ok(()),
            Err(err)
                if err.matches(gio::IOErrorEnum::NotSupported)
                    || err.matches(gio::IOErrorEnum::WouldRecurse) => {}
            Err(err) => return Err(err),
        }
    }

    let mut copied = is_move.then(Vec::new);
    copy_tree(&mut copied, source, destination, &info, cancel, &mut progress)?;
    if let Some(items) = copied {
        for item in &items {
            unchanged(
                &item.source,
                item.source_id.as_deref(),
                item.source_etag.as_deref(),
                item.source_link.as_deref(),
                item.kind,
                cancel,
            )?;
            unchanged(
                &item.target,
                item.target_id.as_deref(),
                item.target_etag.as_deref(),
                item.target_link.as_deref(),
                item.kind,
                cancel,
            )?;
        }
        for item in items {
            item.source.delete(Some(cancel))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn tmpdir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "plume-transfer-test-{name}-{}",
            glib::uuid_string_random()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn preserves_files_links_and_blocks_recursive_copy() {
        let base = tmpdir("copy");
        let src = base.join("папка 1");
        fs::create_dir(&src).unwrap();
        fs::set_permissions(&src, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(src.join("file"), b"data".repeat(1024)).unwrap();
        symlink("file", src.join("link")).unwrap();
        symlink("missing", src.join("broken")).unwrap();
        fs::create_dir(src.join("sub")).unwrap();
        fs::write(src.join("sub/.hidden"), "secret").unwrap();

        let dst = base.join("папка 2");
        let cancel = gio::Cancellable::new();
        transfer_file(&gio::File::for_path(&src), &gio::File::for_path(&dst), false, &cancel, |_, _| {}).unwrap();

        assert_eq!(fs::read(dst.join("file")).unwrap(), b"data".repeat(1024));
        assert_eq!(fs::read_link(dst.join("link")).unwrap(), std::path::Path::new("file"));
        assert_eq!(fs::read_link(dst.join("broken")).unwrap(), std::path::Path::new("missing"));
        assert_eq!(fs::read_to_string(dst.join("sub/.hidden")).unwrap(), "secret");
        assert_eq!(fs::metadata(&dst).unwrap().permissions().mode() & 0o777, 0o700);

        let alias = base.join("alias");
        symlink(&src, &alias).unwrap();
        let err = transfer_file(
            &gio::File::for_path(&src),
            &gio::File::for_path(alias.join("loop")),
            false,
            &cancel,
            |_, _| {},
        );
        assert!(err.is_err());
        assert!(!src.join("loop").exists());

        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn cancellation_cleans_up_partial_file() {
        let base = tmpdir("cancel");
        let src = base.join("file");
        fs::write(&src, b"data".repeat(8192)).unwrap();
        let dst = base.join("dest");
        let cancel = gio::Cancellable::new();
        let c = cancel.clone();
        let res = transfer_file(
            &gio::File::for_path(&src),
            &gio::File::for_path(&dst),
            false,
            &cancel,
            move |_, _| c.cancel(),
        );
        assert!(res.is_err());
        let entries: Vec<_> = fs::read_dir(&base).unwrap().flatten().collect();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].file_name(), "file");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn symlink_move_verification_succeeds() {
        let base = tmpdir("symlink-move");
        let target_file = base.join("target");
        fs::write(&target_file, b"hello").unwrap();
        let src_link = base.join("src-link");
        let dst_link = base.join("dst-link");
        symlink(&target_file, &src_link).unwrap();
        let cancel = gio::Cancellable::new();
        let src_g = gio::File::for_path(&src_link);
        let dst_g = gio::File::for_path(&dst_link);
        let info = src_g
            .query_info(ATTRIBUTES, gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, Some(&cancel))
            .unwrap();
        let mut copied = Some(Vec::new());
        copy_tree(&mut copied, &src_g, &dst_g, &info, &cancel, &mut |_, _| {}).unwrap();
        for item in copied.unwrap() {
            unchanged(
                &item.source,
                item.source_id.as_deref(),
                item.source_etag.as_deref(),
                item.source_link.as_deref(),
                item.kind,
                &cancel,
            )
            .unwrap();
            unchanged(
                &item.target,
                item.target_id.as_deref(),
                item.target_etag.as_deref(),
                item.target_link.as_deref(),
                item.kind,
                &cancel,
            )
            .unwrap();
        }
        let _ = fs::remove_dir_all(base);
    }
}
