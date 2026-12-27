//! Only display preferences and a guide acknowledgement persist. Data paths, table contents and
//! reconciliation settings never enter the serialization format.
use super::theme::Appearance;
use anyhow::{Result, ensure};
use gpui::{App, Task};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
};

const LIMIT: u64 = 4096;

#[derive(Default, Copy, Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Display {
    pub appearance: Appearance,
    // None follows the platform, even after switching themes.
    pub reduce_motion: Option<bool>,
    // A settings file that predates the guide belongs to a returning user.
    #[serde(default = "existing_installation")]
    pub guide_seen: bool,
}

fn existing_installation() -> bool {
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Storage {
    Local,
    Temporary,
    Unavailable,
}

struct Target {
    path: PathBuf,
    previous: Option<Display>,
    revision: u64,
}

fn inspect(path: &Path) -> Result<(Option<Display>, bool)> {
    let parent = path
        .parent()
        .expect("preferences have an application directory");
    match parent.symlink_metadata() {
        Ok(meta) => ensure!(meta.is_dir(), "invalid settings directory"),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok((None, true)),
        Err(e) => return Err(e.into()),
    }
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok((None, true)),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        meta.is_file() && meta.len() <= LIMIT,
        "invalid settings file"
    );
    let mut bytes = Vec::new();
    File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= LIMIT as usize, "oversized settings");
    Ok((
        Some(serde_json::from_slice(&bytes)?),
        !meta.permissions().readonly(),
    ))
}

impl Target {
    fn save(&mut self, revision: u64, values: Display) -> Result<()> {
        // A previous dialog may still be closing while another save or
        // application shutdown is queued on the background executor.
        if revision <= self.revision {
            return Ok(());
        }
        if self.previous.unwrap_or_default() != values {
            let parent = self.path.parent().expect("settings directory");
            fs::create_dir_all(parent)?;
            let (previous, writable) = inspect(&self.path)?;
            ensure!(
                writable && previous == self.previous,
                "settings changed externally"
            );
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            serde_json::to_writer(&mut file, &values)?;
            file.write_all(b"\n")?;
            file.flush()?;
            if previous.is_none() {
                file.persist_noclobber(&self.path)?;
            } else {
                file.persist(&self.path)?;
            }
            self.previous = Some(values);
        }
        self.revision = revision;
        Ok(())
    }
}

pub(super) struct Preferences {
    pub values: Cell<Display>,
    pub storage: Cell<Storage>,
    file: Option<Arc<Mutex<Target>>>,
    revision: Cell<u64>,
}

impl Preferences {
    pub fn load(ephemeral: bool) -> Rc<Self> {
        if ephemeral {
            return Rc::new(Self::session(Storage::Temporary));
        }
        let local = dirs::config_local_dir()
            .filter(|base| base.is_absolute())
            .and_then(|base| Self::open(base.join("RowLens/preferences.json")).ok());
        Rc::new(local.unwrap_or_else(|| Self::session(Storage::Unavailable)))
    }

    fn session(storage: Storage) -> Self {
        Self {
            values: Cell::default(),
            storage: Cell::new(storage),
            file: None,
            revision: Cell::default(),
        }
    }

    fn open(path: PathBuf) -> Result<Self> {
        let (previous, writable) = inspect(&path)?;
        let mut prefs = Self::session(Storage::Unavailable);
        prefs.values.set(previous.unwrap_or_default());
        if writable {
            prefs.file = Some(Arc::new(Mutex::new(Target {
                path,
                previous,
                revision: 0,
            })));
            prefs.storage.set(Storage::Local);
        }
        Ok(prefs)
    }

    pub fn update(&self, apply: impl FnOnce(&mut Display)) {
        let mut values = self.values.get();
        apply(&mut values);
        if self.values.replace(values) != values {
            self.revision.set(self.revision.get() + 1);
        }
    }

    // The only mutex is held on background threads. Opening or dismissing a
    // dialog is independent of any file write that may still be in progress.
    pub fn save(&self, cx: &App) -> Task<bool> {
        let revision = self.revision.get();
        let Some(file) = &self.file else {
            return Task::ready(true);
        };
        if revision == 0 || self.storage.get() != Storage::Local {
            return Task::ready(true);
        }
        let values = self.values.get();
        let file = file.clone();
        cx.background_executor().spawn(async move {
            file.lock()
                .is_ok_and(|mut file| file.save(revision, values).is_ok())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dark() -> Display {
        Display {
            appearance: Appearance::Dark,
            reduce_motion: None,
            guide_seen: true,
        }
    }

    fn target(path: PathBuf) -> Target {
        Target {
            path,
            previous: None,
            revision: 0,
        }
    }

    #[test]
    fn unchanged_or_ephemeral_sessions_create_no_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("RowLens/preferences.json");
        let prefs = Preferences::open(path.clone()).unwrap();
        assert_eq!(prefs.values.get(), Display::default());
        prefs.update(|p| p.appearance = Appearance::Dark);
        prefs.update(|p| p.appearance = Appearance::System);
        target(path.clone()).save(2, prefs.values.get()).unwrap();
        assert!(!path.parent().unwrap().exists());
        let session = Preferences::load(true);
        assert!(session.file.is_none() && session.storage.get() == Storage::Temporary);
    }

    #[test]
    fn guide_is_new_only_without_an_existing_preference_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        let fresh = Preferences::open(path.clone()).unwrap();
        assert!(!fresh.values.get().guide_seen);
        assert!(!path.exists());
        fs::write(&path, br#"{"appearance":"dark","reduce_motion":null}"#).unwrap();
        let legacy = Preferences::open(path.clone()).unwrap();
        assert!(legacy.values.get().guide_seen);
        assert_eq!(legacy.values.get().appearance, Appearance::Dark);
        assert!(!fs::read_to_string(path).unwrap().contains("guide_seen"));
    }

    #[test]
    fn saves_display_options_and_guide_flag_without_superseded_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("RowLens/preferences.json");
        let mut file = target(path.clone());
        file.save(1, dark()).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"appearance":"dark", "reduce_motion": null, "guide_seen": true})
        );
        let prefs = Preferences::open(path.clone()).unwrap();
        prefs.update(|p| p.reduce_motion = Some(false));
        prefs.update(|p| p.appearance = Appearance::Light);
        file.save(3, prefs.values.get()).unwrap();
        file.save(2, dark()).unwrap();
        assert_eq!(
            inspect(&path).unwrap().0,
            Some(Display {
                appearance: Appearance::Light,
                reduce_motion: Some(false),
                guide_seen: true,
            })
        );
        file.save(4, Display::default()).unwrap();
        assert_eq!(inspect(&path).unwrap().0, Some(Display::default()));
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn rejects_damaged_or_unrecognized_settings_without_replacing_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        for bytes in [
            b"{".to_vec(),
            br#"{"appearance":"future"}"#.to_vec(),
            br#"{"appearance":"light","other":1}"#.to_vec(),
            br#"{"appearance":"dark","reduce_motion":"false"}"#.to_vec(),
            vec![b' '; LIMIT as usize + 1],
        ] {
            fs::write(&path, &bytes).unwrap();
            assert!(Preferences::open(path.clone()).is_err());
            assert!(target(path.clone()).save(1, dark()).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn read_only_and_externally_edited_settings_are_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");
        let mut other = target(path.clone());
        other.save(1, dark()).unwrap();
        let mut stale = target(path.clone());
        let light = Display {
            appearance: Appearance::Light,
            reduce_motion: Some(true),
            guide_seen: true,
        };
        assert!(stale.save(1, light).is_err());
        let original = path.metadata().unwrap().permissions();
        let mut permissions = original.clone();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        let prefs = Preferences::open(path.clone()).unwrap();
        assert!(prefs.file.is_none() && prefs.storage.get() == Storage::Unavailable);
        assert_eq!(prefs.values.get(), dark());
        assert!(other.save(2, light).is_err());
        fs::set_permissions(&path, original).unwrap();
        assert_eq!(inspect(&path).unwrap().0, Some(dark()));
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinked_files_and_application_directories() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let actual = dir.path().join("actual");
        fs::create_dir(&actual).unwrap();
        let path = actual.join("preferences.json");
        target(path.clone()).save(1, dark()).unwrap();
        let linked = dir.path().join("preferences.json");
        symlink(&path, &linked).unwrap();
        assert!(Preferences::open(linked).is_err());
        let linked_dir = dir.path().join("RowLens");
        symlink(&actual, &linked_dir).unwrap();
        assert!(Preferences::open(linked_dir.join("preferences.json")).is_err());
    }
}
