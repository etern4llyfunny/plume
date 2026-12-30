use gtk::{gio, glib, prelude::*};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub enum SortMode {
    Name = 0,
    Size = 1,
    Type = 2,
    Modified = 3,
}

impl SortMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Size => "size",
            Self::Type => "type",
            Self::Modified => "modified",
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name {
            "size" => Self::Size,
            "type" => Self::Type,
            "modified" => Self::Modified,
            _ => Self::Name,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub enum ViewMode {
    Icons = 0,
    List = 1,
    Compact = 2,
}

impl ViewMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Icons => "icons",
            Self::List => "list",
            Self::Compact => "compact",
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name {
            "icons" => Self::Icons,
            "compact" => Self::Compact,
            _ => Self::List,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobKind {
    Copy,
    Move,
    Trash,
    Delete,
    Restore,
    EmptyTrash,
    Archive,
    Extract,
    Rename,
    Mkdir,
}

#[derive(Clone, Copy, Debug)]
pub struct ViewSettings {
    pub view_mode: ViewMode,
    pub sort_mode: SortMode,
    pub descending: bool,
    pub folders_first: bool,
    pub icon_size: i32,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            view_mode: ViewMode::List,
            sort_mode: SortMode::Name,
            descending: false,
            folders_first: true,
            icon_size: 64,
        }
    }
}

impl ViewSettings {
    pub fn load() -> Self {
        let mut settings = Self::default();
        let path = glib::user_config_dir().join("plume/files.ini");
        let key = glib::KeyFile::new();
        if key.load_from_file(path, glib::KeyFileFlags::NONE).is_err() {
            return settings;
        }
        if let Ok(view) = key.string("View", "mode") {
            settings.view_mode = ViewMode::from_name(&view);
        }
        if let Ok(sort) = key.string("View", "sort") {
            settings.sort_mode = SortMode::from_name(&sort);
        }
        if let Ok(desc) = key.boolean("View", "descending") {
            settings.descending = desc;
        }
        if let Ok(ff) = key.boolean("View", "folders_first") {
            settings.folders_first = ff;
        }
        if let Ok(size) = key.integer("View", "icon_size")
            && (32..=128).contains(&size)
        {
            settings.icon_size = size;
        }
        settings
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = glib::user_config_dir().join("plume");
        std::fs::create_dir_all(&dir)
            .map_err(|_| "Не удалось сохранить настройки вида.".to_owned())?;
        let path = dir.join("files.ini");
        let key = glib::KeyFile::new();
        key.set_string("View", "mode", self.view_mode.as_str());
        key.set_string("View", "sort", self.sort_mode.as_str());
        key.set_boolean("View", "descending", self.descending);
        key.set_boolean("View", "folders_first", self.folders_first);
        key.set_integer("View", "icon_size", self.icon_size);
        key.save_to_file(path)
            .map_err(|error| error.message().to_owned())
    }
}

pub fn is_home(file: &gio::File) -> bool {
    file.path().is_some_and(|p| p == glib::home_dir())
}

pub fn display_title_for_file(file: &gio::File) -> String {
    if is_home(file) {
        return "Домой".to_owned();
    }
    if file.parent().is_none() {
        if file.has_uri_scheme("trash") {
            return "Корзина".to_owned();
        }
        if file.has_uri_scheme("network") {
            return "Сеть".to_owned();
        }
    }
    match file.basename() {
        Some(name) if !name.as_os_str().is_empty() => name.to_string_lossy().into_owned(),
        _ => "/".to_owned(),
    }
}

pub fn is_directory(info: &gio::FileInfo) -> bool {
    matches!(
        info.file_type(),
        gio::FileType::Directory | gio::FileType::Mountable
    )
}

pub fn format_modified(info: &gio::FileInfo) -> String {
    if !info.has_attribute("time::modified") {
        return "—".to_owned();
    }
    info.modification_date_time()
        .and_then(|dt| dt.to_local().ok())
        .and_then(|local| local.format("%d.%m.%Y  %H:%M").ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "—".to_owned())
}

pub fn object_word(count: u32) -> &'static str {
    if (11..=14).contains(&(count % 100)) {
        "объектов"
    } else if count % 10 == 1 {
        "объект"
    } else if (2..=4).contains(&(count % 10)) {
        "объекта"
    } else {
        "объектов"
    }
}

pub fn archive_folder_name(basename: &str) -> String {
    const EXTS: &[&str] = &[
        ".tar.gz", ".tar.xz", ".tar.zst", ".tar.bz2", ".zip", ".7z", ".rar", ".tar", ".gz", ".xz",
    ];
    let lower = basename.to_ascii_lowercase();
    for ext in EXTS {
        if basename.len() > ext.len() && lower.ends_with(ext) {
            let candidate = &basename[..basename.len() - ext.len()];
            if valid_entry_name(candidate) {
                return candidate.to_owned();
            }
        }
    }
    basename.to_owned()
}

pub fn format_unix_mode(mode: u32) -> String {
    let kind = match mode & 0o170000 {
        0o040000 => 'd',
        0o120000 => 'l',
        0o020000 => 'c',
        0o060000 => 'b',
        0o010000 => 'p',
        0o140000 => 's',
        _ => '-',
    };
    let mut chars = [kind, '-', '-', '-', '-', '-', '-', '-', '-', '-'];
    let rwx = ['r', 'w', 'x'];
    for i in 0..9 {
        if mode & (1 << (8 - i)) != 0 {
            chars[i + 1] = rwx[i % 3];
        }
    }
    if mode & 0o4000 != 0 {
        chars[3] = if mode & 0o0100 != 0 { 's' } else { 'S' };
    }
    if mode & 0o2000 != 0 {
        chars[6] = if mode & 0o0010 != 0 { 's' } else { 'S' };
    }
    if mode & 0o1000 != 0 {
        chars[9] = if mode & 0o0001 != 0 { 't' } else { 'T' };
    }
    chars.into_iter().collect()
}

pub fn step_icon_size(current: i32, direction: i32) -> i32 {
    const SIZES: [i32; 5] = [32, 48, 64, 96, 128];
    if direction > 0 {
        SIZES.into_iter().find(|&s| s > current).unwrap_or(128)
    } else if direction < 0 {
        SIZES
            .into_iter()
            .rev()
            .find(|&s| s < current)
            .unwrap_or(32)
    } else {
        64
    }
}

pub fn parse_clipboard_uris(text: &str, gnome_files: bool) -> (bool, Vec<gio::File>) {
    let cut = gnome_files && text.lines().next() == Some("cut");
    let files = text
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.contains('\0')
                && (line.starts_with("file://")
                    || line.starts_with("smb://")
                    || line.starts_with("sftp://"))
        })
        .map(gio::File::for_uri)
        .collect();
    (cut, files)
}

pub fn valid_entry_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && name != "." && name != ".."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_object_pluralization_handles_teens() {
        assert_eq!(object_word(0), "объектов");
        assert_eq!(object_word(1), "объект");
        assert_eq!(object_word(2), "объекта");
        assert_eq!(object_word(5), "объектов");
        assert_eq!(object_word(11), "объектов");
        assert_eq!(object_word(21), "объект");
        assert_eq!(object_word(24), "объекта");
    }

    #[test]
    fn strips_compound_and_simple_archive_extensions() {
        assert_eq!(archive_folder_name("backup.TAR.GZ"), "backup");
        assert_eq!(archive_folder_name("docs.zip"), "docs");
        assert_eq!(archive_folder_name(".zip"), ".zip");
        assert_eq!(archive_folder_name("..zip"), "..zip");
        assert_eq!(archive_folder_name("...zip"), "...zip");
        assert_eq!(archive_folder_name("readme.txt"), "readme.txt");
    }

    #[test]
    fn formats_unix_modes_and_validates_names() {
        assert_eq!(format_unix_mode(0o040755), "drwxr-xr-x");
        assert_eq!(format_unix_mode(0o100644), "-rw-r--r--");
        assert_eq!(format_unix_mode(0o120777), "lrwxrwxrwx");
        assert_eq!(format_unix_mode(0o104755), "-rwsr-xr-x");
        assert_eq!(format_unix_mode(0o041777), "drwxrwxrwt");
        assert_eq!(format_unix_mode(0o010600), "prw-------");
        assert!(valid_entry_name("report.pdf"));
        assert!(!valid_entry_name(""));
        assert!(!valid_entry_name("."));
        assert!(!valid_entry_name(".."));
        assert!(!valid_entry_name("a/b"));
    }

    #[test]
    fn steps_icon_sizes_and_parses_clipboard_lists() {
        assert_eq!(step_icon_size(64, 1), 96);
        assert_eq!(step_icon_size(128, 1), 128);
        assert_eq!(step_icon_size(32, -1), 32);
        assert_eq!(step_icon_size(96, 0), 64);
        let (cut, files) = parse_clipboard_uris("cut\nfile:///tmp/a\nignore\nsftp://h/b\n", true);
        let (cut_crlf, files_crlf) = parse_clipboard_uris("cut\r\nfile:///tmp/c\r\n", true);
        assert!(cut_crlf);
        assert_eq!(files_crlf.len(), 1);
        assert!(cut);
        assert_eq!(files.len(), 2);
        let (cut2, _) = parse_clipboard_uris("cut\nfile:///tmp/a\n", false);
        assert!(!cut2);
    }
}
