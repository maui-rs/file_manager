use super::*;
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read, Write},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};
const MAX_ENTRIES: usize = 16_384;
const MAX_FILE: u64 = 256 * 1024 * 1024;
const MAX_TOTAL: u64 = 512 * 1024 * 1024;

fn validate(path: &str) -> Result<()> {
    ensure!(
        path.len() <= 4096 && path.split('/').count() <= 128,
        "path too long"
    );
    if !path.is_empty() {
        for name in path.split('/') {
            validate_name(name)?;
        }
    }
    Ok(())
}
fn join(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}/{name}")
    }
}
fn under(path: &str, prefix: &str) -> bool {
    prefix.is_empty()
        || path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|s| s.starts_with('/'))
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: String,
    pub directory: bool,
    pub size: u64,
}
pub struct Archive {
    bytes: Vec<u8>,
    items: Vec<Item>,
}
impl Archive {
    pub fn inspect(bytes: Vec<u8>) -> Result<Self> {
        let mut zip = ZipArchive::new(Cursor::new(&bytes))?;
        ensure!(zip.len() <= MAX_ENTRIES, "too many ZIP entries");
        let mut items = Vec::new();
        let mut total = 0u64;
        let mut paths = BTreeMap::new();
        for i in 0..zip.len() {
            let f = zip.by_index(i)?;
            let path = f.name().strip_suffix('/').unwrap_or(f.name());
            ensure!(
                f.enclosed_name().is_some() && !path.is_empty() && !f.is_symlink(),
                "unsafe ZIP entry"
            );
            validate(path)?;
            ensure!(f.size() <= MAX_FILE, "file exceeds ZIP limit");
            total += f.size();
            ensure!(total <= MAX_TOTAL, "archive exceeds ZIP limit");
            let name = path.to_lowercase();
            ensure!(
                paths.insert(name, f.is_dir()).is_none(),
                "duplicate ZIP entry"
            );
            items.push(Item {
                path: path.into(),
                directory: f.is_dir(),
                size: f.size(),
            })
        }
        for name in paths.keys() {
            for (i, _) in name.match_indices('/') {
                ensure!(
                    paths.get(&name[..i]) != Some(&false),
                    "file shadows ZIP folder"
                );
            }
        }
        drop(zip);
        Ok(Self { bytes, items })
    }
    pub fn items(&self) -> &[Item] {
        &self.items
    }
    /// Selected entries are archive paths. A selected folder includes descendants.
    pub fn selected(
        &self,
        prefix: &str,
        selected: &BTreeSet<String>,
    ) -> Result<Vec<(usize, String)>> {
        validate(prefix)?;
        for key in selected {
            validate(key)?;
        }
        let mut paths = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            if item.path == prefix
                || !under(&item.path, prefix)
                || !selected.iter().any(|p| under(&item.path, p))
            {
                continue;
            }
            let relative = if prefix.is_empty() {
                &item.path[..]
            } else {
                &item.path[prefix.len() + 1..]
            };
            paths.push((i, relative.to_string()));
        }
        Ok(paths)
    }
    pub async fn conflicts(
        &self,
        workspace: &Workspace,
        target: &str,
        prefix: &str,
        selected: &BTreeSet<String>,
    ) -> Result<BTreeSet<String>> {
        validate(target)?;
        let mut out = BTreeSet::new();
        for (i, key) in self.selected(prefix, selected)? {
            let path = join(target, &key);
            if let Some(existing) = workspace.find(&path).await? {
                ensure!(
                    existing.entry.directory == self.items[i].directory,
                    "file and directory collision: {path}"
                );
                if !existing.entry.directory {
                    out.insert(path);
                }
            }
        }
        Ok(out)
    }
    pub async fn import(
        &self,
        workspace: &Workspace,
        target: &str,
        prefix: &str,
        selected: &BTreeSet<String>,
        confirmed: &BTreeSet<String>,
    ) -> Result<usize> {
        let _guard = workspace.begin()?;
        let conflicts = self.conflicts(workspace, target, prefix, selected).await?;
        ensure!(
            conflicts.is_subset(confirmed),
            "unconfirmed file conflicts: {:?}",
            conflicts.difference(confirmed).collect::<Vec<_>>()
        );
        let mut zip = ZipArchive::new(Cursor::new(&self.bytes))?;
        let mut files = 0;
        for (i, key) in self.selected(prefix, selected)? {
            let path = join(target, &key);
            let item = &self.items[i];
            if item.directory {
                workspace.resolve(&path, true).await?;
                continue;
            }
            let mut bytes = Vec::new();
            zip.by_index(i)?
                .take(item.size + 1)
                .read_to_end(&mut bytes)?;
            ensure!(
                bytes.len() as u64 == item.size,
                "invalid uncompressed length"
            );
            workspace
                .install(&path, &bytes, conflicts.contains(&path))
                .await?;
            files += 1;
        }
        Ok(files)
    }
}
struct Guard(Rc<Cell<bool>>);
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.set(false)
    }
}
#[derive(Clone)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub root: Resource,
    busy: Rc<Cell<bool>>,
}
impl Workspace {
    pub fn new(id: impl Into<String>, name: impl Into<String>, root: Resource) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            root,
            busy: Default::default(),
        }
    }
    pub fn busy(&self) -> bool {
        self.busy.get()
    }
    fn begin(&self) -> Result<Guard> {
        ensure!(!self.busy.replace(true), "workspace is busy");
        Ok(Guard(self.busy.clone()))
    }
    async fn resolve(&self, key: &str, create: bool) -> Result<Resource> {
        validate(key)?;
        let mut dir = self.root.clone();
        if !key.is_empty() {
            for part in key.split('/') {
                dir = dir.child(part, true, create).await?;
            }
        }
        Ok(dir)
    }
    pub async fn find(&self, key: &str) -> Result<Option<Resource>> {
        validate(key)?;
        let mut file = self.root.clone();
        if !key.is_empty() {
            for name in key.split('/') {
                let Some(child) = file
                    .list()
                    .await?
                    .into_iter()
                    .find(|r| r.entry.name == name)
                else {
                    return Ok(None);
                };
                file = child;
            }
        }
        Ok(Some(file))
    }
    pub async fn create_directory(&self, path: &str) -> Result<Resource> {
        let _guard = self.begin()?;
        self.resolve(path, true).await
    }
    pub async fn entries(&self, path: &str, recursive: bool) -> Result<Vec<(String, Resource)>> {
        let mut stack = vec![(path.to_owned(), self.resolve(path, false).await?)];
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        while let Some((prefix, dir)) = stack.pop() {
            ensure!(seen.insert(dir.entry.path.clone()), "circular folder");
            for child in dir.list().await? {
                let key = join(&prefix, &child.entry.name);
                validate(&key)?;
                if child.entry.directory && recursive {
                    stack.push((key.clone(), child.clone()));
                }
                out.push((key, child));
                ensure!(out.len() <= MAX_ENTRIES, "too many files");
            }
        }
        Ok(out)
    }
    async fn install(&self, path: &str, bytes: &[u8], overwrite: bool) -> Result<()> {
        validate(path)?;
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        let dir = self.resolve(parent, true).await?;
        if dir.remote() {
            dir.manager
                .host
                .transfer(
                    json!({"op":"install","path":dir.entry.path,"name":name,"overwrite":overwrite}),
                    bytes,
                )
                .await?;
            Ok(())
        } else {
            dir.child(name, false, false)
                .await?
                .save(bytes, overwrite)
                .await
        }
    }
    pub async fn import_files(
        &self,
        dir: &str,
        files: &[Resource],
        confirmed: &BTreeSet<String>,
    ) -> Result<usize> {
        let _guard = self.begin()?;
        let mut keys = BTreeSet::new();
        for f in files {
            validate_name(&f.entry.name)?;
            let key = join(dir, &f.entry.name);
            ensure!(keys.insert(key.to_lowercase()), "duplicate file: {key}");
            ensure!(
                confirmed.contains(&key) || self.find(&key).await?.is_none(),
                "unconfirmed conflict: {key}"
            );
        }
        for f in files {
            let key = join(dir, &f.entry.name);
            self.install(&key, &f.read().await?, confirmed.contains(&key))
                .await?;
        }
        Ok(files.len())
    }
    pub async fn export_zip(&self, path: &str) -> Result<Vec<u8>> {
        let _guard = self.begin()?;
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let mut total = 0u64;
        for (key, r) in self.entries(path, true).await? {
            let name = if path.is_empty() {
                &key[..]
            } else {
                &key[path.len() + 1..]
            };
            let opts = SimpleFileOptions::default();
            if r.entry.directory {
                zip.add_directory(format!("{name}/"), opts)?;
            } else {
                zip.start_file(name, opts)?;
                let mut reader = r.reader(0, None)?;
                while let Some(chunk) = reader.next().await? {
                    total += chunk.len() as u64;
                    ensure!(
                        total <= MAX_TOTAL && reader.position <= MAX_FILE,
                        "ZIP export exceeds limits"
                    );
                    zip.write_all(&chunk)?;
                }
            }
        }
        Ok(zip.finish()?.into_inner())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn archive_round_trip_and_conflicts() {
        futures_lite::future::block_on(async {
            let tmp = tempfile::tempdir().unwrap();
            let mut services = Services::default();
            register(&mut services).unwrap();
            let api = services.get::<FileManager>().unwrap();
            let w = Workspace::new("test", "Test", api.path(tmp.path().to_str().unwrap()));
            w.create_directory("src/empty").await.unwrap();
            w.import_files(
                "src",
                &[api.bytes("note.txt", b"hello".to_vec())],
                &BTreeSet::new(),
            )
            .await
            .unwrap();
            let archive = Archive::inspect(w.export_zip("").await.unwrap()).unwrap();
            let select = BTreeSet::from(["src".into()]);
            archive
                .import(&w, "dst", "src", &select, &BTreeSet::new())
                .await
                .unwrap();
            assert_eq!(
                w.find("dst/note.txt")
                    .await
                    .unwrap()
                    .unwrap()
                    .read_range(1, 3)
                    .await
                    .unwrap(),
                b"ell"
            );
            assert!(w.find("dst/empty").await.unwrap().is_some());
            assert!(
                archive
                    .import(&w, "dst", "src", &select, &BTreeSet::new())
                    .await
                    .is_err()
            );
            let conflicts = archive.conflicts(&w, "dst", "src", &select).await.unwrap();
            assert_eq!(conflicts, BTreeSet::from(["dst/note.txt".into()]));
            assert_eq!(
                archive
                    .import(&w, "dst", "src", &select, &conflicts)
                    .await
                    .unwrap(),
                1
            );
            assert!(w.create_directory("../outside").await.is_err());
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(tmp.path(), tmp.path().join("loop")).unwrap();
                assert!(w.create_directory("loop/through").await.is_err());
            }
        });
    }
    #[test]
    fn invalid_paths() {
        for key in [
            "/tmp/bin", "C:/w", "../etc", "a\\b", "b//c", "NUL", "d/.", "a/../out",
        ] {
            assert!(validate(key).is_err(), "{key}");
        }
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file("../bad", SimpleFileOptions::default())
            .unwrap();
        assert!(Archive::inspect(writer.finish().unwrap().into_inner()).is_err());
    }
}
