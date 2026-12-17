//! Crew storage in a local or shared folder (amendments: folder store), for development and
//! the two-instances test.
//!
//! - [`DirStore`]: the [`Store`] contract on a folder. `write_new` links a finished temp file
//!   into place, so readers never see half a file and a second writer gets `AlreadyExists`.
//!   Its clock is the file system's: `written_at` is a file's modification time and `now()`
//!   writes and stats a temp file.
//! - [`FolderConnector`] / [`FolderCrew`]: link `dirttown-sync://join/folder?path=<urlencoded>#<code>`.
//!   The creator is the first manager; managers are listed in `managers.json`, the current
//!   join code in `invite.json`, removed devices in `removed/<device>.json`.

use crate::model::{member_path, CrewFile, MemberFile};
use crate::util::{crockford, fmt_time, fmt_time_ms, mtime, new_id, now, random_bytes, write_atomic};
use async_trait::async_trait;
use dts_api::{ActionError, Connected, Connector, CrewAddress, CrewStore, Entry, FileLimit, JoinPreview, Store, StoreError, StoreKind};
use percent_encoding::{percent_decode_str, utf8_percent_encode, NON_ALPHANUMERIC};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const TMP_DIR: &str = ".tmp";
/// The largest file a folder crew takes: the same as a Cloudflare crew's Worker.
pub const MAX_FILE: u64 = 200 * 1024 * 1024;

fn check_size(data: &[u8]) -> Result<(), StoreError> {
    if data.len() as u64 > MAX_FILE {
        Err(StoreError::TooLarge)
    } else {
        Ok(())
    }
}

fn io_err(e: std::io::Error) -> StoreError {
    match e.kind() {
        std::io::ErrorKind::NotFound => StoreError::NotFound,
        std::io::ErrorKind::AlreadyExists => StoreError::AlreadyExists,
        std::io::ErrorKind::PermissionDenied => StoreError::Unauthorized,
        _ => StoreError::Other(e.to_string()),
    }
}

pub struct DirStore {
    root: PathBuf,
}

impl DirStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        DirStore { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn full(&self, path: &str) -> Result<PathBuf, StoreError> {
        let ok = !path.is_empty()
            && path.is_ascii()
            && !path.contains('\\')
            && !path.contains(':')
            && path.split('/').all(|s| !s.is_empty() && s != "." && s != ".." && !s.starts_with('.'));
        if !ok {
            return Err(StoreError::Rejected);
        }
        Ok(self.root.join(path))
    }

    fn temp(&self, data: &[u8]) -> Result<PathBuf, StoreError> {
        let dir = self.root.join(TMP_DIR);
        std::fs::create_dir_all(&dir).map_err(io_err)?;
        let p = dir.join(format!("{}.tmp", crockford(&random_bytes::<10>())));
        std::fs::write(&p, data).map_err(io_err)?;
        Ok(p)
    }

    /// Replaces any file (folder-crew bookkeeping: `managers.json`, `invite.json`).
    pub(crate) fn replace(&self, path: &str, data: &[u8]) -> Result<(), StoreError> {
        let full = self.full(path)?;
        write_atomic(&full, data).map_err(io_err)
    }

    fn list_sync(&self, prefix: &str) -> Result<Vec<Entry>, StoreError> {
        fn walk(root: &Path, dir: &Path, prefix: &str, out: &mut Vec<Entry>) -> std::io::Result<()> {
            for e in std::fs::read_dir(dir)? {
                let e = e?;
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                let p = e.path();
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                let meta = e.metadata()?;
                if meta.is_dir() {
                    // Only descend where the prefix can still match.
                    let dir_rel = format!("{rel}/");
                    if dir_rel.starts_with(prefix) || prefix.starts_with(&dir_rel) {
                        walk(root, &p, prefix, out)?;
                    }
                } else if rel.starts_with(prefix) {
                    out.push(Entry { path: rel, size: meta.len(), written_at: fmt_time_ms(mtime(&meta)) });
                }
            }
            Ok(())
        }
        let mut out = Vec::new();
        match walk(&self.root, &self.root, prefix, &mut out) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_err(e)),
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }
}

#[async_trait]
impl Store for DirStore {
    async fn list(&self, prefix: &str) -> Result<Vec<Entry>, StoreError> {
        self.list_sync(prefix)
    }

    async fn read(&self, path: &str) -> Result<Vec<u8>, StoreError> {
        std::fs::read(self.full(path)?).map_err(io_err)
    }

    async fn write_new(&self, path: &str, data: &[u8]) -> Result<(), StoreError> {
        let full = self.full(path)?;
        check_size(data)?;
        if full.exists() {
            return Err(StoreError::AlreadyExists);
        }
        if let Some(d) = full.parent() {
            std::fs::create_dir_all(d).map_err(io_err)?;
        }
        let tmp = self.temp(data)?;
        let r = std::fs::hard_link(&tmp, &full);
        let _ = std::fs::remove_file(&tmp);
        match r {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists || full.exists() => Err(StoreError::AlreadyExists),
            Err(_) => {
                // File systems without hard links: exclusive create, then write.
                use std::io::Write;
                let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&full).map_err(io_err)?;
                f.write_all(data).map_err(io_err)
            }
        }
    }

    async fn write_own(&self, path: &str, data: &[u8]) -> Result<(), StoreError> {
        let full = self.full(path)?;
        check_size(data)?;
        if let Some(d) = full.parent() {
            std::fs::create_dir_all(d).map_err(io_err)?;
        }
        let tmp = self.temp(data)?;
        std::fs::rename(&tmp, &full).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            io_err(e)
        })
    }

    async fn delete(&self, path: &str) -> Result<(), StoreError> {
        match std::fs::remove_file(self.full(path)?) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io_err(e)),
        }
    }

    async fn now(&self) -> Result<String, StoreError> {
        let tmp = self.temp(b"clock")?;
        let meta = std::fs::metadata(&tmp).map_err(io_err);
        let _ = std::fs::remove_file(&tmp);
        Ok(fmt_time_ms(mtime(&meta?)))
    }

    async fn file_limit(&self) -> Result<FileLimit, StoreError> {
        Ok(FileLimit { max: MAX_FILE, needs_update: false })
    }
}

// ---------------------------------------------------------------- folder crews

#[derive(Debug, Clone, Serialize, Deserialize)]
struct InviteFile {
    code: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ManagersFile {
    managers: Vec<String>,
}

pub const LINK_PREFIX: &str = "dirttown-sync://join/folder?path=";

pub fn folder_link(root: &Path, code: &str) -> String {
    format!("{LINK_PREFIX}{}#{code}", utf8_percent_encode(&root.to_string_lossy(), NON_ALPHANUMERIC))
}

pub fn parse_folder_link(link: &str) -> Option<(PathBuf, String)> {
    let rest = link.trim().strip_prefix(LINK_PREFIX)?;
    let (path, code) = rest.split_once('#')?;
    let path = percent_decode_str(path).decode_utf8().ok()?.to_string();
    if path.is_empty() || code.is_empty() {
        return None;
    }
    Some((PathBuf::from(path), code.to_string()))
}

fn join_code() -> String {
    crockford(&random_bytes::<16>())
}

/// One folder crew, as seen by one device.
pub struct FolderCrew {
    store: DirStore,
    device: String,
}

impl FolderCrew {
    pub fn new(root: PathBuf, device: &str) -> Self {
        FolderCrew { store: DirStore::new(root), device: device.to_string() }
    }

    fn removed(&self) -> bool {
        self.store.root.join("removed").join(format!("{}.json", self.device)).exists()
    }

    fn check(&self) -> Result<(), StoreError> {
        if self.removed() {
            Err(StoreError::Removed)
        } else {
            Ok(())
        }
    }

    fn read_managers(&self) -> ManagersFile {
        std::fs::read(self.store.root.join("managers.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn write_managers(&self, m: &ManagersFile) -> Result<(), StoreError> {
        self.store.replace("managers.json", &serde_json::to_vec_pretty(m).unwrap())
    }

    fn code(&self) -> Option<String> {
        std::fs::read(self.store.root.join("invite.json")).ok().and_then(|b| serde_json::from_slice::<InviteFile>(&b).ok()).map(|i| i.code)
    }

    fn require_manager(&self) -> Result<ManagersFile, StoreError> {
        self.check()?;
        let m = self.read_managers();
        if m.managers.contains(&self.device) {
            Ok(m)
        } else {
            Err(StoreError::Unauthorized)
        }
    }
}

#[async_trait]
impl Store for FolderCrew {
    async fn list(&self, prefix: &str) -> Result<Vec<Entry>, StoreError> {
        self.check()?;
        self.store.list(prefix).await
    }
    async fn read(&self, path: &str) -> Result<Vec<u8>, StoreError> {
        self.check()?;
        self.store.read(path).await
    }
    async fn write_new(&self, path: &str, data: &[u8]) -> Result<(), StoreError> {
        self.check()?;
        self.store.write_new(path, data).await
    }
    async fn write_own(&self, path: &str, data: &[u8]) -> Result<(), StoreError> {
        self.check()?;
        let own = [member_path(&self.device), crate::model::baton_path(&self.device)];
        if !own.iter().any(|p| p == path) {
            return Err(StoreError::Unauthorized);
        }
        self.store.write_own(path, data).await
    }
    async fn delete(&self, path: &str) -> Result<(), StoreError> {
        self.check()?;
        self.store.delete(path).await
    }
    async fn now(&self) -> Result<String, StoreError> {
        self.store.now().await
    }
    async fn file_limit(&self) -> Result<FileLimit, StoreError> {
        self.store.file_limit().await
    }
}

#[async_trait]
impl CrewStore for FolderCrew {
    async fn managers(&self) -> Result<Vec<String>, StoreError> {
        self.check()?;
        Ok(self.read_managers().managers)
    }

    async fn make_manager(&self, device: &str) -> Result<(), StoreError> {
        let mut m = self.require_manager()?;
        if !m.managers.iter().any(|d| d == device) {
            m.managers.push(device.to_string());
            self.write_managers(&m)?;
        }
        Ok(())
    }

    async fn step_down(&self) -> Result<(), StoreError> {
        let mut m = self.require_manager()?;
        if m.managers.len() < 2 {
            return Err(StoreError::Rejected);
        }
        m.managers.retain(|d| *d != self.device);
        self.write_managers(&m)
    }

    /// A manager removes a member; any device may remove itself (leave). The last manager
    /// cannot be removed.
    async fn remove_member(&self, device: &str) -> Result<(), StoreError> {
        self.check()?;
        let mut m = self.read_managers();
        if device != self.device && !m.managers.contains(&self.device) {
            return Err(StoreError::Unauthorized);
        }
        if m.managers.iter().any(|d| d == device) {
            if m.managers.len() < 2 {
                return Err(StoreError::Rejected);
            }
            m.managers.retain(|d| d != device);
            self.write_managers(&m)?;
        }
        if device != self.device {
            let marker = serde_json::json!({ "device": device, "by": self.device, "at": fmt_time(now()) });
            self.store.replace(&format!("removed/{device}.json"), marker.to_string().as_bytes())?;
            // The removed member's link stops working (as with the crew Worker).
            self.store.replace("invite.json", &serde_json::to_vec(&InviteFile { code: join_code() }).unwrap())?;
        }
        let _ = self.store.delete(&member_path(device)).await;
        let _ = self.store.delete(&crate::model::baton_path(device)).await;
        Ok(())
    }

    async fn renew_invite(&self) -> Result<String, StoreError> {
        self.require_manager()?;
        let code = join_code();
        self.store.replace("invite.json", &serde_json::to_vec(&InviteFile { code: code.clone() }).unwrap())?;
        Ok(folder_link(&self.store.root, &code))
    }

    async fn invite_link(&self) -> Result<Option<String>, StoreError> {
        self.check()?;
        if !self.read_managers().managers.contains(&self.device) {
            return Ok(None);
        }
        Ok(self.code().map(|c| folder_link(&self.store.root, &c)))
    }
}

pub struct FolderConnector;

impl FolderConnector {
    fn open_link(link: &str) -> Result<(PathBuf, CrewFile, String), ActionError> {
        let (root, code) = parse_folder_link(link).ok_or(ActionError::BadLink)?;
        let crew: CrewFile = std::fs::read(root.join("crew.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or(ActionError::Store(StoreError::Network))?;
        let current = FolderCrew::new(root.clone(), "").code();
        if current.as_deref() != Some(code.as_str()) {
            return Err(ActionError::Store(StoreError::LinkRenewed));
        }
        Ok((root, crew, code))
    }

    fn crew_id(root: &Path, crew: &CrewFile) -> String {
        crew.crew.clone().unwrap_or_else(|| root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
    }
}

#[async_trait]
impl Connector for FolderConnector {
    fn kind(&self) -> StoreKind {
        StoreKind::Folder
    }

    fn handles(&self, link: &str) -> bool {
        link.trim().starts_with(LINK_PREFIX)
    }

    /// `credential` is the folder; the crew lives in `<folder>/<crew ID>/`.
    async fn create(
        &self,
        name: &str,
        credential: &str,
        device: &str,
        _member_name: &str,
        progress: &(dyn Fn(&str, f32) + Send + Sync),
    ) -> Result<Connected, ActionError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 40 {
            return Err(ActionError::Other("crew name must be 1-40 characters".into()));
        }
        let crew = new_id();
        let root = PathBuf::from(credential).join(&crew);
        std::fs::create_dir_all(&root).map_err(|e| ActionError::Other(e.to_string()))?;
        progress("folder", 0.3);
        let store = DirStore::new(root.clone());
        let file = CrewFile { layout: 1, name: name.to_string(), created_at: fmt_time(now()), created_by: device.to_string(), crew: Some(crew.clone()) };
        store.write_new("crew.json", &serde_json::to_vec_pretty(&file).unwrap()).await?;
        let code = join_code();
        store.replace("invite.json", &serde_json::to_vec(&InviteFile { code: code.clone() }).unwrap())?;
        store.replace("managers.json", &serde_json::to_vec_pretty(&ManagersFile { managers: vec![device.to_string()] }).unwrap())?;
        progress("done", 1.0);
        Ok(Connected {
            address: CrewAddress { crew, name: name.to_string(), kind: StoreKind::Folder, address: root.to_string_lossy().to_string(), created_by_me: true },
            secret: code,
            store: Arc::new(FolderCrew::new(root, device)),
        })
    }

    async fn preview(&self, link: &str) -> Result<JoinPreview, ActionError> {
        let (root, crew, _) = Self::open_link(link)?;
        let store = DirStore::new(root);
        let mut members = Vec::new();
        for e in store.list("members/").await? {
            if let Some(m) = store.read(&e.path).await.ok().and_then(|b| serde_json::from_slice::<MemberFile>(&b).ok()) {
                members.push(m.name);
            }
        }
        let worlds = store.list("worlds/").await?.iter().filter(|e| e.path.ends_with("/world.json")).count() as u32;
        Ok(JoinPreview { crew_name: crew.name, members, worlds })
    }

    async fn join(&self, link: &str, device: &str, _member_name: &str) -> Result<Connected, ActionError> {
        let (root, crew, code) = Self::open_link(link)?;
        let _ = std::fs::remove_file(root.join("removed").join(format!("{device}.json")));
        let id = Self::crew_id(&root, &crew);
        let created_by_me = crew.created_by == device;
        Ok(Connected {
            address: CrewAddress { crew: id, name: crew.name, kind: StoreKind::Folder, address: root.to_string_lossy().to_string(), created_by_me },
            secret: code,
            store: Arc::new(FolderCrew::new(root, device)),
        })
    }

    async fn reconnect(&self, address: &CrewAddress, _secret: &str, device: &str) -> Result<Arc<dyn CrewStore>, ActionError> {
        let root = PathBuf::from(&address.address);
        if !root.join("crew.json").is_file() {
            return Err(ActionError::Store(StoreError::Network));
        }
        Ok(Arc::new(FolderCrew::new(root, device)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn dir_store_contract() {
        let d = tempfile::tempdir().unwrap();
        let s = DirStore::new(d.path());
        s.write_new("worlds/W/v/a.json", b"1").await.unwrap();
        assert_eq!(s.write_new("worlds/W/v/a.json", b"2").await, Err(StoreError::AlreadyExists));
        assert_eq!(s.read("worlds/W/v/a.json").await.unwrap(), b"1");
        s.write_own("members/D.json", b"a").await.unwrap();
        s.write_own("members/D.json", b"b").await.unwrap();
        assert_eq!(s.read("members/D.json").await.unwrap(), b"b");
        s.write_new("worlds/W2/world.json", b"x").await.unwrap();
        let l: Vec<String> = s.list("worlds/W/").await.unwrap().into_iter().map(|e| e.path).collect();
        assert_eq!(l, vec!["worlds/W/v/a.json"]);
        assert_eq!(s.list("").await.unwrap().len(), 3);
        assert_eq!(s.read("nope.json").await, Err(StoreError::NotFound));
        s.delete("members/D.json").await.unwrap();
        s.delete("members/D.json").await.unwrap();
        assert!(s.read("../x").await.is_err());
        let big = vec![7u8; 20 * 1024 * 1024];
        s.write_new("worlds/W/blobs/big.save", &big).await.unwrap();
        assert_eq!(s.read("worlds/W/blobs/big.save").await.unwrap(), big);
        // the same limit as a crew Worker: 200 MB
        let over = vec![0u8; MAX_FILE as usize + 1];
        assert_eq!(s.write_new("worlds/W/blobs/over.save", &over).await, Err(StoreError::TooLarge));
        assert_eq!(s.read("worlds/W/blobs/over.save").await, Err(StoreError::NotFound));
        assert_eq!(s.file_limit().await.unwrap().max, MAX_FILE);
        let now = crate::util::parse_time(&s.now().await.unwrap()).unwrap();
        assert!((now - crate::util::now()).num_seconds().abs() < 5);
    }

    #[tokio::test]
    async fn concurrent_write_new_one_wins() {
        let d = tempfile::tempdir().unwrap();
        let s = Arc::new(DirStore::new(d.path()));
        let mut tasks = Vec::new();
        for i in 0..8u8 {
            let s = s.clone();
            tasks.push(tokio::spawn(async move { s.write_new("worlds/W/choice/x.json", &[i]).await }));
        }
        let mut ok = 0;
        for t in tasks {
            if t.await.unwrap().is_ok() {
                ok += 1;
            }
        }
        assert_eq!(ok, 1);
    }

    #[tokio::test]
    async fn folder_crew_managers_and_invite() {
        let d = tempfile::tempdir().unwrap();
        let c = FolderConnector;
        let made = c.create("Sunday Diggers", &d.path().to_string_lossy(), "A", "Anna", &|_, _| {}).await.unwrap();
        let link = made.store.invite_link().await.unwrap().unwrap();
        assert!(c.handles(&link));
        let p = c.preview(&link).await.unwrap();
        assert_eq!(p.crew_name, "Sunday Diggers");
        let b = c.join(&link, "B", "Ben").await.unwrap();
        assert_eq!(b.address.crew, made.address.crew);
        assert_eq!(b.store.invite_link().await.unwrap(), None);
        assert_eq!(b.store.renew_invite().await, Err(StoreError::Unauthorized));
        // The last manager can't step down.
        assert_eq!(made.store.step_down().await, Err(StoreError::Rejected));
        made.store.make_manager("B").await.unwrap();
        assert!(b.store.invite_link().await.unwrap().is_some());
        made.store.step_down().await.unwrap();
        assert_eq!(b.store.managers().await.unwrap(), vec!["B".to_string()]);
        // Renewing stops the old link; members keep working.
        let new_link = b.store.renew_invite().await.unwrap();
        assert!(matches!(c.join(&link, "C", "Chris").await, Err(ActionError::Store(StoreError::LinkRenewed))));
        let cc = c.join(&new_link, "C", "Chris").await.unwrap();
        made.store.list("").await.unwrap();
        // Removing a member.
        b.store.remove_member("C").await.unwrap();
        assert_eq!(cc.store.list("").await, Err(StoreError::Removed));
        assert!(matches!(c.join("dirttown-sync://join/folder?path=#", "C", "C").await, Err(ActionError::BadLink)));
    }
}
