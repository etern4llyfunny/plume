use super::{
    FileApp,
    model::{
        JobKind, archive_folder_name, display_title_for_file, format_modified, format_unix_mode,
        parse_clipboard_uris, valid_entry_name,
    },
};
use gtk::{Align, Orientation, gdk, gio, glib, pango, prelude::*};
use std::{
    ffi::OsString,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

const PASTE_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Default)]
struct ProgressState {
    bytes: i64,
    total: i64,
    item: usize,
}

fn name_available(file: &gio::File) -> Result<bool, glib::Error> {
    match file.query_info(
        "standard::type",
        gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
        gio::Cancellable::NONE,
    ) {
        Ok(_) => Ok(false),
        Err(err) if err.matches(gio::IOErrorEnum::NotFound) => Ok(true),
        Err(err) => Err(err),
    }
}

fn unique_destination(directory: &gio::File, source: &gio::File) -> Option<gio::File> {
    let basename = source.basename()?;
    let name = basename.to_string_lossy();
    if name.is_empty() || name.contains(['/', '\0']) {
        return None;
    }
    let candidate = directory.child(&basename);
    if name_available(&candidate).ok()? {
        return Some(candidate);
    }
    let (stem, suffix) = match name.rfind('.') {
        Some(pos) if pos > 0 => (&name[..pos], &name[pos..]),
        _ => (name.as_ref(), ""),
    };
    for i in 1..10_000u32 {
        let next = if i == 1 {
            format!("{stem} (копия){suffix}")
        } else {
            format!("{stem} (копия {i}){suffix}")
        };
        let candidate = directory.child(next);
        if name_available(&candidate).ok()? {
            return Some(candidate);
        }
    }
    None
}

fn delete_recursive(file: &gio::File) -> Result<(), String> {
    if !file.has_uri_scheme("trash")
        && file.query_file_type(gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, gio::Cancellable::NONE)
            == gio::FileType::Directory
    {
        let enumerator = file
            .enumerate_children(
                "standard::name",
                gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                gio::Cancellable::NONE,
            )
            .map_err(|e| e.message().to_owned())?;
        while let Some(info) = enumerator
            .next_file(gio::Cancellable::NONE)
            .map_err(|e| e.message().to_owned())?
        {
            delete_recursive(&file.child(info.name()))?;
        }
    }
    file.delete(gio::Cancellable::NONE)
        .map_err(|e| e.message().to_owned())
}

fn run_archive_command(working_dir: &Path, args: &[OsString]) -> Result<(), String> {
    let output = Command::new("bsdtar")
        .args(args)
        .current_dir(working_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if text.is_empty() {
        Err("Операция с архивом не выполнена.".to_owned())
    } else {
        Err(text)
    }
}

fn create_temp_subdir(parent: &Path) -> Result<PathBuf, String> {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for attempt in 0..1000u64 {
        let candidate = parent.join(format!(".plume-archive-{}-{attempt}", seed.wrapping_add(attempt as u128)));
        match std::fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err.to_string()),
        }
    }
    Err("Не удалось создать временный каталог для архива.".to_owned())
}

fn archive_files(files: &[gio::File], destination: &gio::File, name: Option<&str>) -> Result<(), String> {
    let Some(directory) = destination.path() else {
        return Err("Архивы можно создавать только в локальной папке.".to_owned());
    };
    let archive_name = name.filter(|s| !s.is_empty()).unwrap_or("Архив.zip");
    let archive = unique_destination(destination, &destination.child(archive_name))
        .ok_or_else(|| "Не удалось подобрать имя архива.".to_owned())?;

    for file in files {
        if file.parent().is_none_or(|p| !p.equal(destination)) {
            return Err("Архив можно создать только из файлов одной локальной папки.".to_owned());
        }
    }

    let temp_dir = create_temp_subdir(&directory)?;
    let staged_path = temp_dir.join(archive_name);
    let staged = gio::File::for_path(&staged_path);
    let mut args: Vec<OsString> = vec![
        OsString::from("-c"),
        OsString::from("-a"),
        OsString::from("-f"),
        staged_path.as_os_str().to_os_string(),
        OsString::from("--"),
    ];
    for file in files {
        let Some(base) = file.basename() else {
            continue;
        };
        // An unprefixed @name instructs bsdtar to read another archive.
        let mut entry = OsString::from("./");
        entry.push(base.as_os_str());
        args.push(entry);
    }
    let result = run_archive_command(&directory, &args).and_then(|()| {
        plume::sync_path(&staged_path).map_err(|e| e.message().to_owned())?;
        staged
            .move_(
                &archive,
                gio::FileCopyFlags::NO_FALLBACK_FOR_MOVE,
                gio::Cancellable::NONE,
                None,
            )
            .map_err(|e| e.message().to_owned())?;
        plume::sync_dir(&directory).map_err(|e| e.message().to_owned())
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&staged_path);
    }
    let _ = std::fs::remove_dir(&temp_dir);
    result
}

fn extract_archives(files: &[gio::File], destination: &gio::File) -> Result<(), String> {
    let Some(directory) = destination.path() else {
        return Err("Распаковка доступна только в локальной папке.".to_owned());
    };
    for file in files {
        let Some(source_path) = file.path() else {
            return Err("Выбранный архив недоступен как локальный файл.".to_owned());
        };
        let basename = file
            .basename()
            .map(|b| b.to_string_lossy().into_owned())
            .unwrap_or_default();
        let folder_name = archive_folder_name(&basename);
        let folder = unique_destination(destination, &destination.child(&folder_name))
            .ok_or_else(|| "Не удалось подобрать имя папки для распаковки.".to_owned())?;
        folder
            .make_directory(gio::Cancellable::NONE)
            .map_err(|e| e.message().to_owned())?;
        let Some(folder_path) = folder.path() else {
            return Err("Не удалось подобрать имя папки для распаковки.".to_owned());
        };
        let args: Vec<OsString> = vec![
            OsString::from("-x"),
            OsString::from("-k"),
            OsString::from("--no-same-owner"),
            OsString::from("-f"),
            source_path.as_os_str().to_os_string(),
            OsString::from("-C"),
            folder_path.as_os_str().to_os_string(),
        ];
        if let Err(err) = run_archive_command(&directory, &args) {
            let _ = std::fs::remove_dir_all(&folder_path);
            return Err(err);
        }
        let _ = plume::sync_dir(&folder_path);
        let _ = plume::sync_dir(&directory);
    }
    Ok(())
}

fn run_job_worker(
    kind: JobKind,
    file_uris: &[String],
    dest_uri: Option<&str>,
    name: Option<&str>,
    cancel: &gio::Cancellable,
    progress: &Arc<Mutex<ProgressState>>,
) -> Result<Vec<String>, glib::Error> {
    let io_err = |msg: String| glib::Error::new(gio::IOErrorEnum::Failed, &msg);
    let destination = dest_uri.map(gio::File::for_uri);
    let files: Vec<gio::File> = file_uris.iter().map(|u| gio::File::for_uri(u)).collect();
    let mut affected = Vec::new();
    let mut record = |f: &gio::File| {
        let uri = f.uri().to_string();
        if !affected.contains(&uri) {
            affected.push(uri);
        }
    };
    if let Some(dest) = destination.as_ref() {
        record(dest);
    }

    match kind {
        JobKind::Mkdir => {
            let dest = destination.ok_or_else(|| io_err("Нет целевой папки.".into()))?;
            let folder_name = name.ok_or_else(|| io_err("Нет имени папки.".into()))?;
            dest.child(folder_name)
                .make_directory(gio::Cancellable::NONE)?;
            if let Some(path) = dest.path() {
                let _ = plume::sync_dir(&path);
            }
            return Ok(affected);
        }
        JobKind::Archive => {
            let dest = destination.ok_or_else(|| io_err("Нет целевой папки.".into()))?;
            archive_files(&files, &dest, name).map_err(io_err)?;
            return Ok(affected);
        }
        JobKind::Extract => {
            let dest = destination.ok_or_else(|| io_err("Нет целевой папки.".into()))?;
            extract_archives(&files, &dest).map_err(io_err)?;
            return Ok(affected);
        }
        JobKind::EmptyTrash => {
            let trash = gio::File::for_uri("trash:///");
            record(&trash);
            let enumerator = trash.enumerate_children(
                "standard::name",
                gio::FileQueryInfoFlags::NONE,
                Some(cancel),
            )?;
            let mut names = Vec::new();
            while let Some(info) = enumerator.next_file(Some(cancel))? {
                names.push(info.name());
            }
            for item_name in names {
                if cancel.is_cancelled() {
                    return Err(glib::Error::new(
                        gio::IOErrorEnum::Cancelled,
                        "Операция отменена.",
                    ));
                }
                delete_recursive(&trash.child(item_name)).map_err(io_err)?;
            }
            return Ok(affected);
        }
        _ => {}
    }

    for (index, file) in files.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(glib::Error::new(
                gio::IOErrorEnum::Cancelled,
                "Операция отменена.",
            ));
        }
        if let Some(parent) = file.parent() {
            record(&parent);
        }
        match kind {
            JobKind::Trash => {
                record(&gio::File::for_uri("trash:///"));
                file.trash(gio::Cancellable::NONE)?;
            }
            JobKind::Delete => {
                delete_recursive(file).map_err(io_err)?;
            }
            JobKind::Restore => {
                record(&gio::File::for_uri("trash:///"));
                let info = file.query_info(
                    "trash::orig-path",
                    gio::FileQueryInfoFlags::NONE,
                    gio::Cancellable::NONE,
                )?;
                let Some(orig) = info.attribute_byte_string("trash::orig-path") else {
                    return Err(glib::Error::new(
                        gio::IOErrorEnum::NotFound,
                        "Исходное расположение файла неизвестно.",
                    ));
                };
                let orig_path = PathBuf::from(orig);
                if orig_path.as_os_str().is_empty()
                    || orig_path
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
                    || !orig_path.is_absolute()
                {
                    return Err(glib::Error::new(
                        gio::IOErrorEnum::InvalidFilename,
                        "Некорректное исходное расположение файла.",
                    ));
                }
                if let Some(parent_dir) = orig_path.parent() {
                    std::fs::create_dir_all(parent_dir).map_err(|e| io_err(e.to_string()))?;
                }
                let orig_file = gio::File::for_path(&orig_path);
                if let Some(orig_parent) = orig_file.parent() {
                    record(&orig_parent);
                }
                let restore_target = if name_available(&orig_file)? {
                    orig_file
                } else if let Some(parent) = orig_file.parent()
                    && let Some(alt) = unique_destination(&parent, &orig_file)
                {
                    alt
                } else {
                    return Err(glib::Error::new(
                        gio::IOErrorEnum::Exists,
                        "Не удалось подобрать свободное имя для восстановления.",
                    ));
                };
                file.move_(
                    &restore_target,
                    gio::FileCopyFlags::NOFOLLOW_SYMLINKS,
                    gio::Cancellable::NONE,
                    None,
                )?;
            }
            JobKind::Rename => {
                let new_name = name.ok_or_else(|| io_err("Нет нового имени.".into()))?;
                let parent = file.parent().ok_or_else(|| io_err("Нет родительской папки.".into()))?;
                let target = parent.child(new_name);
                if !file.equal(&target) {
                    file.move_(
                        &target,
                        gio::FileCopyFlags::NOFOLLOW_SYMLINKS
                            | gio::FileCopyFlags::NO_FALLBACK_FOR_MOVE,
                        gio::Cancellable::NONE,
                        None,
                    )?;
                    if let Some(path) = parent.path() {
                        let _ = plume::sync_dir(&path);
                    }
                }
            }
            JobKind::Copy | JobKind::Move => {
                {
                    let mut st = progress.lock().unwrap_or_else(|e| e.into_inner());
                    st.item = index;
                    st.bytes = 0;
                    st.total = 0;
                }
                let dest = destination
                    .as_ref()
                    .ok_or_else(|| io_err("Нет целевой папки.".into()))?;
                if dest.equal(file) || dest.has_prefix(file) {
                    return Err(glib::Error::new(
                        gio::IOErrorEnum::InvalidArgument,
                        "Нельзя поместить папку внутрь неё самой.",
                    ));
                }
                if kind == JobKind::Move
                    && file.parent().is_some_and(|p| {
                        if p.equal(dest) {
                            return true;
                        }
                        if p.is_native()
                            && dest.is_native()
                            && let (Some(pp), Some(dp)) = (p.path(), dest.path())
                            && let (Ok(pc), Ok(dc)) =
                                (std::fs::canonicalize(pp), std::fs::canonicalize(dp))
                        {
                            return pc == dc;
                        }
                        false
                    })
                {
                    continue;
                }
                let target = unique_destination(dest, file).ok_or_else(|| {
                    glib::Error::new(
                        gio::IOErrorEnum::Exists,
                        "Не удалось подобрать свободное имя файла.",
                    )
                })?;
                let prog = progress.clone();
                plume::transfer_file(file, &target, kind == JobKind::Move, cancel, |bytes, total| {
                    let mut st = prog.lock().unwrap_or_else(|e| e.into_inner());
                    st.bytes = bytes;
                    st.total = total;
                })?;
            }
            _ => unreachable!(),
        }
    }
    Ok(affected)
}

pub fn start_job(
    app: &Rc<FileApp>,
    kind: JobKind,
    files: Vec<gio::File>,
    destination: Option<gio::File>,
    name: Option<String>,
) {
    let hold = app.application.hold();
    let show_bar = matches!(kind, JobKind::Copy | JobKind::Move) && !files.is_empty();
    let cancel = gio::Cancellable::new();
    let progress = Arc::new(Mutex::new(ProgressState::default()));
    let file_uris: Vec<String> = files.iter().map(|f| f.uri().to_string()).collect();
    let dest_uri = destination.as_ref().map(|f| f.uri().to_string());

    let transfer_entry = if show_bar {
        let row = gtk::Box::new(Orientation::Horizontal, 12);
        row.add_css_class("pf-status");
        let label = plume::label("", "");
        label.set_ellipsize(pango::EllipsizeMode::Middle);
        label.set_hexpand(true);
        let bar = gtk::ProgressBar::new();
        bar.set_tooltip_text(Some("Ход передачи текущего файла"));
        bar.set_valign(Align::Center);
        let stop = plume::icon_button(
            c"process-stop-symbolic",
            c"Остановить передачу. Готовые копии останутся на месте",
        );
        let cancel_btn = cancel.clone();
        stop.connect_clicked(move |btn| {
            btn.set_sensitive(false);
            cancel_btn.cancel();
        });
        row.append(&label);
        row.append(&bar);
        row.append(&stop);
        row.set_visible(false);
        if let Some(transfers) = app.transfers.borrow().as_ref() {
            transfers.append(&row);
        }
        app.running_transfers.borrow_mut().push(row.clone());

        let files_clone = files.clone();
        let progress_clone = progress.clone();
        let row_clone = row.clone();
        let timer = glib::timeout_add_local(Duration::from_millis(200), move || {
            let (bytes, total, index) = {
                let st = progress_clone.lock().unwrap_or_else(|e| e.into_inner());
                (st.bytes, st.total, st.item)
            };
            let title = files_clone
                .get(index)
                .map(display_title_for_file)
                .unwrap_or_default();
            let prefix = if kind == JobKind::Move {
                "Перемещение"
            } else {
                "Копирование"
            };
            let text = if total > 0 {
                format!(
                    "{prefix} {}/{} · {title} · {}",
                    index + 1,
                    files_clone.len(),
                    glib::format_size(total as u64)
                )
            } else {
                format!("{prefix} {}/{} · {title}", index + 1, files_clone.len())
            };
            label.set_text(&text);
            if total > 0 {
                bar.set_fraction((bytes as f64 / total as f64).clamp(0.0, 1.0));
            } else {
                bar.pulse();
            }
            row_clone.set_visible(true);
            glib::ControlFlow::Continue
        });
        Some((row, timer))
    } else {
        if let Some(status) = app.status.borrow().as_ref() {
            status.set_text("Выполняется операция с файлами…");
        }
        None
    };

    let app_weak = Rc::downgrade(app);
    let gtk_app = app.application.clone();
    let job_cancel = cancel.clone();
    let dest_uri_hint = dest_uri.clone();
    let file_uris_hint = file_uris.clone();
    glib::spawn_future_local(async move {
        let result = gio::spawn_blocking(move || {
            run_job_worker(
                kind,
                &file_uris,
                dest_uri.as_deref(),
                name.as_deref(),
                &job_cancel,
                &progress,
            )
        })
        .await
        .unwrap_or_else(|_| Err(glib::Error::new(gio::IOErrorEnum::Failed, "Сбой фоновой задачи.")));

        if let Some((row, timer)) = transfer_entry {
            timer.remove();
            if let Some(app) = app_weak.upgrade() {
                app.running_transfers.borrow_mut().retain(|r| r != &row);
                if let Some(transfers) = app.transfers.borrow().as_ref()
                    && row.parent().is_some_and(|p| &p == transfers.upcast_ref::<gtk::Widget>())
                {
                    transfers.remove(&row);
                }
            }
        }

        let affected_uris = match result {
            Ok(uris) => {
                if let Some(app) = app_weak.upgrade()
                    && kind == JobKind::Move
                    && app.clipboard_cut.get()
                {
                    let same_files = {
                        let clip = app.clipboard_files.borrow();
                        clip.len() == files.len()
                            && clip.iter().zip(&files).all(|(a, b)| a.equal(b))
                    };
                    if same_files {
                        if let Some(display) = gdk::Display::default() {
                            let clipboard = display.clipboard();
                            if clipboard.content().as_ref()
                                == app.clipboard_provider.borrow().as_ref()
                            {
                                let _ = clipboard.set_content(None::<&gdk::ContentProvider>);
                            }
                        }
                        app.clipboard_provider.replace(None);
                        app.clipboard_files.borrow_mut().clear();
                        app.clipboard_cut.set(false);
                    }
                }
                uris
            }
            Err(error) => {
                if !error.matches(gio::IOErrorEnum::Cancelled) {
                    if let Some(app) = app_weak.upgrade()
                        && app.window.borrow().is_some()
                    {
                        app.show_message(error.message());
                    } else {
                        let note = gio::Notification::new("Операция с файлами не завершена");
                        note.set_body(Some(error.message()));
                        gtk_app.send_notification(None, &note);
                    }
                }
                let mut uris = Vec::new();
                if let Some(dest) = dest_uri_hint {
                    uris.push(dest);
                }
                for u in &file_uris_hint {
                    if let Some(parent) = gio::File::for_uri(u).parent() {
                        uris.push(parent.uri().to_string());
                    }
                }
                uris
            }
        };

        if let Some(app) = app_weak.upgrade()
            && app.window.borrow().is_some()
        {
            let affected_files: Vec<gio::File> = affected_uris
                .iter()
                .map(|u| gio::File::for_uri(u))
                .collect();
            for tab in app.tabs.borrow().iter() {
                let loc = tab.location.borrow().clone();
                if !loc.is_native() || affected_files.iter().any(|f| f.equal(&loc)) {
                    tab.directory.set_file(gio::File::NONE);
                    tab.directory.set_file(Some(&loc));
                }
            }
            let active = app.active.borrow().clone();
            if let Some(active) = active {
                app.request_free_space(&active);
            }
            app.update_status();
        }
        drop(hold);
    });
}

pub fn copy_selection(app: &Rc<FileApp>, cut: bool) {
    let Some(active) = app.active.borrow().clone() else {
        return;
    };
    let files = active.selected_files();
    if files.is_empty() {
        return;
    }
    let mut uris = String::new();
    let mut gnome = String::from(if cut { "cut" } else { "copy" });
    for file in &files {
        let uri = file.uri();
        uris.push_str(&uri);
        uris.push_str("\r\n");
        gnome.push('\n');
        gnome.push_str(&uri);
    }
    let gnome_provider = gdk::ContentProvider::for_bytes(
        "x-special/gnome-copied-files",
        &glib::Bytes::from_owned(gnome.into_bytes()),
    );
    let uri_provider = gdk::ContentProvider::for_bytes(
        "text/uri-list",
        &glib::Bytes::from_owned(uris.as_bytes().to_vec()),
    );
    let text_provider = gdk::ContentProvider::for_value(&uris.to_value());
    let provider = gdk::ContentProvider::new_union(&[gnome_provider, uri_provider, text_provider]);
    let Some(window) = app.window.borrow().clone() else {
        return;
    };
    if window.clipboard().set_content(Some(&provider)).is_err() {
        app.show_message("Не удалось поместить файлы в буфер обмена.");
        return;
    }
    app.clipboard_provider.replace(Some(provider));
    app.clipboard_files.replace(files);
    app.clipboard_cut.set(cut);
    if let Some(status) = app.status.borrow().as_ref() {
        status.set_text(if cut {
            "Готово к перемещению"
        } else {
            "Скопировано в буфер"
        });
    }
}

pub fn copy_paths(app: &Rc<FileApp>) {
    let Some(active) = app.active.borrow().clone() else {
        return;
    };
    let mut files = active.selected_files();
    if files.is_empty() {
        files.push(active.location.borrow().clone());
    }
    let text: String = files
        .iter()
        .map(|f| f.parse_name().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    if let Some(window) = app.window.borrow().as_ref() {
        window.clipboard().set_text(&text);
    }
    if let Some(status) = app.status.borrow().as_ref() {
        status.set_text(if files.len() == 1 {
            "Путь скопирован"
        } else {
            "Пути скопированы"
        });
    }
}

pub fn cancel_paste(app: &FileApp) {
    if let Some(cancel) = app.pending_paste.borrow_mut().take() {
        cancel.cancel();
    }
}

pub fn paste_files(app: &Rc<FileApp>) {
    let Some(active) = app.active.borrow().clone() else {
        return;
    };
    cancel_paste(app);
    let destination = active.location.borrow().clone();
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let clipboard = display.clipboard();
    let clip_files = app.clipboard_files.borrow().clone();
    let use_internal = !clip_files.is_empty()
        && clipboard.content().as_ref() == app.clipboard_provider.borrow().as_ref();
    if use_internal {
        start_job(
            app,
            if app.clipboard_cut.get() {
                JobKind::Move
            } else {
                JobKind::Copy
            },
            clip_files,
            Some(destination),
            None,
        );
        return;
    }

    let cancel = gio::Cancellable::new();
    app.pending_paste.replace(Some(cancel.clone()));
    let app_weak = Rc::downgrade(app);
    let cancel_check = cancel.clone();
    let types = [
        "x-special/gnome-copied-files",
        "text/uri-list",
        "text/plain;charset=utf-8",
        "text/plain",
    ];
    clipboard.read_async(&types, glib::Priority::DEFAULT, Some(&cancel), move |result| {
        let Some(app) = app_weak.upgrade() else { return };
        let (stream, mime) = match result {
            Ok(pair) => pair,
            Err(err) => {
                if app.pending_paste.borrow().as_ref() == Some(&cancel_check) {
                    app.pending_paste.borrow_mut().take();
                    if err.matches(gio::IOErrorEnum::NotFound) {
                        app.show_message("В буфере обмена нет файлов.");
                    } else {
                        app.show_message(err.message());
                    }
                }
                return;
            }
        };
        let gnome_files = mime == "x-special/gnome-copied-files";
        let buf = vec![0u8; PASTE_LIMIT + 1];
        let app_weak = Rc::downgrade(&app);
        let cancel_read = cancel_check.clone();
        stream.read_all_async(
            buf,
            glib::Priority::DEFAULT,
            Some(&cancel_check),
            move |read_res| {
                let Some(app) = app_weak.upgrade() else { return };
                let is_current = app.pending_paste.borrow().as_ref() == Some(&cancel_read);
                if is_current {
                    app.pending_paste.borrow_mut().take();
                }
                if !is_current || cancel_read.is_cancelled() {
                    return;
                }
                let Ok((bytes, count, err)) = read_res else {
                    return;
                };
                if let Some(err) = err {
                    app.show_message(err.message());
                    return;
                }
                if count > PASTE_LIMIT {
                    app.show_message("Список файлов слишком большой или повреждён.");
                    return;
                }
                let Ok(text) = std::str::from_utf8(&bytes[..count]) else {
                    app.show_message("Список файлов слишком большой или повреждён.");
                    return;
                };
                let (cut, files) = parse_clipboard_uris(text, gnome_files);
                if files.is_empty() {
                    app.show_message("В буфере нет файлов для вставки.");
                    return;
                }
                start_job(
                    &app,
                    if cut { JobKind::Move } else { JobKind::Copy },
                    files,
                    Some(destination),
                    None,
                );
            },
        );
    });
}

pub fn delete_selection(app: &Rc<FileApp>, mut permanent: bool) {
    let Some(active) = app.active.borrow().clone() else {
        return;
    };
    let files = active.selected_files();
    if files.is_empty() {
        return;
    }
    if active.location.borrow().has_uri_scheme("trash") {
        permanent = true;
    }
    if !permanent {
        start_job(app, JobKind::Trash, files, None, None);
        return;
    }
    let Some(window) = app.window.borrow().clone() else {
        return;
    };
    let dialog = gtk::AlertDialog::builder()
        .message("Удалить выбранные файлы навсегда?")
        .buttons(["Отмена", "Удалить"])
        .cancel_button(0)
        .default_button(0)
        .build();
    let app_weak = Rc::downgrade(app);
    dialog.choose(Some(&window), gio::Cancellable::NONE, move |choice| {
        if choice == Ok(1)
            && let Some(app) = app_weak.upgrade()
        {
            start_job(&app, JobKind::Delete, files, None, None);
        }
    });
}

pub fn restore_selection(app: &Rc<FileApp>) {
    let Some(active) = app.active.borrow().clone() else {
        return;
    };
    if !active.location.borrow().has_uri_scheme("trash") {
        app.show_message("Восстановление доступно в корзине.");
        return;
    }
    let files = active.selected_files();
    if !files.is_empty() {
        start_job(app, JobKind::Restore, files, None, None);
    }
}

pub fn empty_trash(app: &Rc<FileApp>) {
    let Some(window) = app.window.borrow().clone() else {
        return;
    };
    let dialog = gtk::AlertDialog::builder()
        .message("Очистить корзину навсегда?")
        .buttons(["Отмена", "Очистить"])
        .cancel_button(0)
        .default_button(0)
        .build();
    let app_weak = Rc::downgrade(app);
    dialog.choose(Some(&window), gio::Cancellable::NONE, move |choice| {
        if choice == Ok(1)
            && let Some(app) = app_weak.upgrade()
        {
            start_job(&app, JobKind::EmptyTrash, Vec::new(), None, None);
        }
    });
}

pub fn ask_name(app: &Rc<FileApp>, kind: JobKind) {
    let Some(active) = app.active.borrow().clone() else {
        return;
    };
    let (files, initial) = if kind == JobKind::Rename {
        let selected = active.selected_files();
        if selected.len() != 1 {
            app.show_message("Для переименования выберите один файл.");
            return;
        }
        let init = selected[0]
            .basename()
            .map(|b| b.to_string_lossy().into_owned())
            .unwrap_or_default();
        (selected, init)
    } else {
        (Vec::new(), "Новая папка".to_owned())
    };
    let Some(parent) = app.window.borrow().clone() else {
        return;
    };
    let directory = active.location.borrow().clone();
    let title = if kind == JobKind::Mkdir {
        "Новая папка"
    } else {
        "Переименовать"
    };
    let window = plume::dialog_window(&parent, title, 360, -1);
    window.add_css_class("pf-dialog");

    let content = gtk::Box::new(Orientation::Vertical, 12);
    content.set_margin_top(20);
    content.set_margin_bottom(20);
    content.set_margin_start(20);
    content.set_margin_end(20);
    let label = plume::label(
        if kind == JobKind::Mkdir {
            "Название новой папки"
        } else {
            "Новое имя файла"
        },
        "",
    );
    let entry = gtk::Entry::new();
    entry.set_text(&initial);
    entry.set_activates_default(true);
    let actions = gtk::Box::new(Orientation::Horizontal, 8);
    actions.set_halign(Align::End);
    let cancel = gtk::Button::with_label("Отмена");
    let accept = gtk::Button::with_label("Готово");
    accept.add_css_class("suggested-action");
    actions.append(&cancel);
    actions.append(&accept);
    content.append(&label);
    content.append(&entry);
    content.append(&actions);
    window.set_child(Some(&content));
    window.set_default_widget(Some(&accept));

    cancel.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| window.destroy()
    ));
    let app_weak = Rc::downgrade(app);
    accept.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[weak]
        entry,
        move |_| {
            let Some(app) = app_weak.upgrade() else { return };
            let name = entry.text().to_string();
            if !valid_entry_name(&name) {
                app.show_message("Укажите допустимое имя без символа «/».");
                return;
            }
            start_job(&app, kind, files.clone(), Some(directory.clone()), Some(name));
            window.destroy();
        }
    ));
    window.present();
    entry.grab_focus();
    entry.select_region(0, -1);
}

fn count_dir_size_recursive(
    dir: &gio::File,
    depth: u32,
    cancel: &gio::Cancellable,
) -> (u64, u32, u32) {
    if depth > 16 || cancel.is_cancelled() {
        return (0, 0, 0);
    }
    let Ok(en) = dir.enumerate_children(
        "standard::name,standard::type,standard::size",
        gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
        Some(cancel),
    ) else {
        return (0, 0, 0);
    };
    let (mut total, mut files, mut dirs) = (0u64, 0u32, 0u32);
    while let Ok(Some(ci)) = en.next_file(Some(cancel)) {
        if cancel.is_cancelled() {
            break;
        }
        if ci.file_type() == gio::FileType::Directory {
            dirs = dirs.saturating_add(1);
            let (st, sf, sd) = count_dir_size_recursive(&dir.child(ci.name()), depth + 1, cancel);
            total = total.saturating_add(st);
            files = files.saturating_add(sf);
            dirs = dirs.saturating_add(sd);
        } else {
            files = files.saturating_add(1);
            total = total.saturating_add(ci.size().max(0) as u64);
        }
    }
    (total, files, dirs)
}

fn make_prop_row_with_label(key: &str, value: &str) -> (gtk::Box, gtk::Label) {
    let row = gtk::Box::new(Orientation::Horizontal, 8);
    let k = plume::label(key, "");
    k.set_size_request(110, -1);
    k.set_opacity(0.72);
    let v = gtk::Label::new(Some(value));
    v.set_xalign(0.0);
    v.set_wrap(true);
    v.set_selectable(true);
    v.set_hexpand(true);
    row.append(&k);
    row.append(&v);
    (row, v)
}

fn make_prop_row(key: &str, value: &str) -> gtk::Box {
    make_prop_row_with_label(key, value).0
}

pub fn show_properties(app: &Rc<FileApp>) {
    let Some(active) = app.active.borrow().clone() else {
        return;
    };
    let files = active.selected_files();
    if files.is_empty() {
        return;
    }
    if files.len() > 1 {
        let sum: u64 = files
            .iter()
            .filter_map(|f| {
                f.query_info(
                    "standard::size",
                    gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                    gio::Cancellable::NONE,
                )
                .ok()
            })
            .map(|info| info.size().max(0) as u64)
            .fold(0u64, u64::saturating_add);
        app.show_message(&format!(
            "Выбрано объектов: {}\nСуммарный размер файлов: {}",
            files.len(),
            glib::format_size(sum)
        ));
        return;
    }
    let file = &files[0];
    let attrs = "standard::display-name,standard::content-type,standard::size,standard::type,time::modified,unix::mode,standard::icon";
    let info = match file
        .query_info(attrs, gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE)
        .or_else(|_| {
            file.query_info(
                attrs,
                gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                gio::Cancellable::NONE,
            )
        }) {
        Ok(info) => info,
        Err(error) => {
            app.show_message(error.message());
            return;
        }
    };
    let Some(parent) = app.window.borrow().clone() else {
        return;
    };
    let path = file.parse_name();
    let local_path = file.path();
    let is_dir = info.file_type() == gio::FileType::Directory;
    let is_symlink = file.query_file_type(
        gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
        gio::Cancellable::NONE,
    ) == gio::FileType::SymbolicLink;
    let initial_size_str = if is_dir {
        "Вычисление…".to_owned()
    } else {
        glib::format_size(info.size().max(0) as u64).to_string()
    };
    let modified = format_modified(&info);
    let ctype = info
        .content_type()
        .unwrap_or_else(|| glib::GString::from("application/octet-stream"));
    let type_desc = gio::content_type_get_description(&ctype);
    let umode = if info.has_attribute("unix::mode") {
        info.attribute_uint32("unix::mode")
    } else {
        0
    };
    let perm_str = format!("{} ({:04o})", format_unix_mode(umode), umode & 0o7777);

    let win = plume::dialog_window(&parent, "Свойства", 460, -1);
    win.add_css_class("pf-dialog");
    let content = gtk::Box::new(Orientation::Vertical, 10);
    content.set_margin_top(20);
    content.set_margin_bottom(20);
    content.set_margin_start(20);
    content.set_margin_end(20);

    let head = gtk::Box::new(Orientation::Horizontal, 12);
    let ico = match info.icon() {
        Some(icon) => gtk::Image::from_gicon(&icon),
        None => gtk::Image::from_icon_name("text-x-generic"),
    };
    ico.set_pixel_size(40);
    let name_lbl = gtk::Label::new(Some(&info.display_name()));
    name_lbl.set_xalign(0.0);
    name_lbl.set_wrap(true);
    name_lbl.set_hexpand(true);
    head.append(&ico);
    head.append(&name_lbl);
    content.append(&head);
    content.append(&make_prop_row("Тип:", &type_desc));
    let (size_row, size_lbl) = make_prop_row_with_label("Размер:", &initial_size_str);
    content.append(&size_row);
    content.append(&make_prop_row("Изменён:", &modified));

    if is_dir {
        let cancel = gio::Cancellable::new();
        let cancel_close = cancel.clone();
        win.connect_destroy(move |_| cancel_close.cancel());
        let uri = file.uri().to_string();
        let size_weak = size_lbl.downgrade();
        glib::MainContext::default().spawn_local(async move {
            let cancel_bg = cancel.clone();
            let res = gio::spawn_blocking(move || {
                let f = gio::File::for_uri(&uri);
                count_dir_size_recursive(&f, 0, &cancel_bg)
            })
            .await;
            if cancel.is_cancelled() {
                return;
            }
            if let Ok((total, fc, dc)) = res
                && let Some(lbl) = size_weak.upgrade()
            {
                lbl.set_text(&format!(
                    "{} ({fc} файлов, {dc} папок)",
                    glib::format_size(total)
                ));
            }
        });
    }

    let perm_row = gtk::Box::new(Orientation::Horizontal, 8);
    let pk = plume::label("Права:", "");
    pk.set_size_request(110, -1);
    pk.set_opacity(0.72);
    let pv = plume::label(&perm_str, "");
    perm_row.append(&pk);
    perm_row.append(&pv);
    content.append(&perm_row);
    content.append(&make_prop_row("Путь:", &path));

    if !is_dir
        && !is_symlink
        && let Some(local_path) = local_path
    {
        let exec_cb = gtk::CheckButton::with_label("Разрешить запуск как программы");
        exec_cb.set_active(umode & 0o111 != 0);
        let reverting = std::rc::Rc::new(std::cell::Cell::new(false));
        let app_weak = Rc::downgrade(app);
        exec_cb.connect_toggled(move |cb| {
            if reverting.get() {
                return;
            }
            use std::os::unix::fs::OpenOptionsExt as _;
            let file_res = std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32 | rustix::fs::OFlags::CLOEXEC.bits() as i32)
                .open(&local_path);
            let file = match file_res {
                Ok(f) => f,
                Err(err) => {
                    reverting.set(true);
                    cb.set_active(!cb.is_active());
                    reverting.set(false);
                    if let Some(a) = app_weak.upgrade() {
                        if err.raw_os_error() == Some(rustix::io::Errno::LOOP.raw_os_error()) {
                            a.show_message("Нельзя менять права символической ссылки.");
                        } else {
                            a.show_message("Файл больше недоступен.");
                        }
                    }
                    return;
                }
            };
            let Ok(meta) = file.metadata() else {
                reverting.set(true);
                cb.set_active(!cb.is_active());
                reverting.set(false);
                if let Some(a) = app_weak.upgrade() {
                    a.show_message("Файл больше недоступен.");
                }
                return;
            };
            let mut mode = meta.permissions().mode() & 0o7777;
            let want_exec = cb.is_active();
            if want_exec {
                let mask = (mode & 0o444) >> 2;
                mode |= if mask != 0 { mask } else { 0o100 };
            } else {
                mode &= !0o111;
            }
            match file.set_permissions(std::fs::Permissions::from_mode(mode)) {
                Ok(()) => {
                    pv.set_text(&format!("{} ({:04o})", format_unix_mode(mode), mode & 0o7777));
                }
                Err(err) => {
                    reverting.set(true);
                    cb.set_active(!want_exec);
                    reverting.set(false);
                    if let Some(a) = app_weak.upgrade() {
                        a.show_message(&format!("Не удалось изменить права: {err}"));
                    }
                }
            }
        });
        content.append(&exec_cb);
    }

    let close_btn = gtk::Button::with_label("Закрыть");
    close_btn.set_halign(Align::End);
    close_btn.connect_clicked(glib::clone!(
        #[weak]
        win,
        move |_| win.destroy()
    ));
    content.append(&close_btn);
    win.set_child(Some(&content));
    win.present();
}

pub fn show_open_with(app: &Rc<FileApp>) {
    let Some(active) = app.active.borrow().clone() else {
        return;
    };
    let files = active.selected_files();
    if files.len() != 1 {
        app.show_message("Выберите один файл для открытия.");
        return;
    }
    let file = files[0].clone();
    let file_info = match file.query_info(
        "standard::content-type",
        gio::FileQueryInfoFlags::NONE,
        gio::Cancellable::NONE,
    ) {
        Ok(info) => info,
        Err(error) => {
            app.show_message(error.message());
            return;
        }
    };
    let ctype = file_info.content_type();
    let apps = ctype
        .as_deref()
        .map(gio::AppInfo::all_for_type)
        .filter(|list| !list.is_empty())
        .unwrap_or_else(gio::AppInfo::all);
    let Some(parent) = app.window.borrow().clone() else {
        return;
    };
    let win = plume::dialog_window(&parent, "Открыть с помощью", 420, 400);
    win.add_css_class("pf-dialog");

    let outer = gtk::Box::new(Orientation::Vertical, 8);
    outer.set_margin_top(12);
    outer.set_margin_bottom(12);
    outer.set_margin_start(12);
    outer.set_margin_end(12);
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    let list = gtk::Box::new(Orientation::Vertical, 5);
    scroll.set_child(Some(&list));
    let set_default = gtk::CheckButton::with_label("Всегда открывать такие файлы выбранной программой");

    for info in apps.into_iter().filter(|a| a.should_show()) {
        let row = gtk::Box::new(Orientation::Horizontal, 8);
        let image = match info.icon() {
            Some(icon) => gtk::Image::from_gicon(&icon),
            None => gtk::Image::from_icon_name("application-x-executable-symbolic"),
        };
        row.append(&image);
        row.append(&plume::label(&info.display_name(), ""));
        let button = gtk::Button::new();
        button.set_child(Some(&row));
        let app_weak = Rc::downgrade(app);
        let file = file.clone();
        let ctype = ctype.clone();
        button.connect_clicked(glib::clone!(
            #[weak]
            win,
            #[weak]
            set_default,
            move |_| {
                if set_default.is_active()
                    && let Some(ctype) = ctype.as_deref()
                    && let Err(error) = info.set_as_default_for_type(ctype)
                    && let Some(app) = app_weak.upgrade()
                {
                    app.show_message(&format!(
                        "Не удалось назначить программу по умолчанию: {}",
                        error.message()
                    ));
                }
                if let Err(error) = info.launch(std::slice::from_ref(&file), gio::AppLaunchContext::NONE)
                    && let Some(app) = app_weak.upgrade()
                {
                    app.show_message(error.message());
                }
                win.destroy();
            }
        ));
        list.append(&button);
    }

    outer.append(&scroll);
    outer.append(&set_default);
    win.set_child(Some(&outer));
    win.present();
}
