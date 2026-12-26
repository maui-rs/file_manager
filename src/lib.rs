//! System pickers, provider-backed files and scoped workspace transfers.
mod archive;
mod bridge;
pub use archive::*;
#[cfg(feature = "ui")]
mod browser;
#[cfg(feature = "ui")]
pub use browser::Browser;
#[cfg(any(
    windows,
    target_os = "freebsd",
    all(target_os = "linux", not(target_env = "ohos"))
))]
mod desktop;

use anyhow::{Context, Result, ensure};
use maui_plugin::Services;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::Path, rc::Rc};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TypeGroup {
    pub label: String,
    pub extensions: Vec<String>,
    pub mime_types: Vec<String>,
    pub identifiers: Vec<String>,
    pub web_wildcards: Vec<String>,
}
impl TypeGroup {
    pub fn extensions(label: &str, extensions: &[&str]) -> Self {
        Self {
            label: label.into(),
            extensions: extensions
                .iter()
                .map(|s| s.trim_start_matches('.').to_owned())
                .collect(),
            ..Self::default()
        }
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Picker {
    pub types: Vec<TypeGroup>,
    pub initial_directory: Option<String>,
    pub suggested_name: Option<String>,
    pub title: Option<String>,
    pub confirm_label: Option<String>,
    pub multiple: bool,
    pub persistent: bool,
    pub prefer_streaming: bool,
    pub show_hidden: bool,
}
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub directory: bool,
    pub size: Option<u64>,
    pub modified: Option<u64>,
    pub mime: Option<String>,
    pub bookmark: Option<String>,
}
impl Entry {
    pub fn at(path: impl Into<String>) -> Self {
        let path = path.into();
        Self {
            name: Path::new(&path)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path,
            directory: false,
            size: None,
            modified: None,
            mime: None,
            bookmark: None,
        }
    }
}
#[derive(Clone)]
pub struct FileManager {
    host: bridge::Bridge,
}
/// Availability on this device, including the app's provider and entitlement configuration.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StorageCapabilities {
    pub pick_directory: bool,
    pub persist_directory: bool,
    pub share_workspaces: bool,
    pub open_in_file_manager: bool,
    pub cloud_disk: bool,
    pub download_directory: bool,
    pub shared_documents_path: Option<String>,
}
pub fn register(s: &mut Services) -> Result<(), &'static str> {
    let host = bridge::Bridge::new(s)?;
    s.register(Rc::new(FileManager { host }))
        .map_err(|_| "duplicate FileManager")
}
#[derive(Clone)]
pub struct Resource {
    pub entry: Entry,
    manager: FileManager,
    data: Option<Rc<[u8]>>,
}
impl FileManager {
    pub async fn capabilities(&self) -> Result<StorageCapabilities> {
        if cfg!(any(
            target_os = "android",
            target_env = "ohos",
            all(target_arch = "wasm32", target_os = "unknown")
        )) {
            let capabilities: StorageCapabilities =
                serde_json::from_value(self.host.call(json!({"op":"capabilities"})).await?)?;
            #[cfg(target_env = "ohos")]
            let capabilities = StorageCapabilities {
                cloud_disk: capabilities.cloud_disk && cloud::available().await,
                ..capabilities
            };
            return Ok(capabilities);
        }
        Ok(StorageCapabilities {
            pick_directory: cfg!(any(
                target_os = "ios",
                target_os = "macos",
                target_os = "linux",
                target_os = "freebsd",
                windows
            )),
            persist_directory: cfg!(any(target_os = "macos", target_os = "ios")),
            open_in_file_manager: cfg!(any(
                target_os = "macos",
                windows,
                target_os = "linux",
                target_os = "freebsd"
            )),
            shared_documents_path: self.shared_documents().await?.map(|dir| dir.entry.path),
            ..Default::default()
        })
    }
    /// Retain the returned bookmark in app storage. Refuse temporary grants here.
    pub async fn persistent_directory(&self, options: &Picker) -> Result<Option<Resource>> {
        ensure!(
            self.capabilities().await?.persist_directory,
            "Persistent folders unavailable"
        );
        let Some(folder) = self
            .directory(&Picker {
                persistent: true,
                ..options.clone()
            })
            .await?
        else {
            return Ok(None);
        };
        if folder.entry.bookmark.as_ref().is_none_or(String::is_empty) {
            folder.release().await?;
            anyhow::bail!("The provider did not issue a persistent grant");
        }
        Ok(Some(folder))
    }
    pub fn resource(&self, entry: Entry) -> Resource {
        Resource {
            manager: self.clone(),
            entry,
            data: None,
        }
    }
    pub fn path(&self, path: impl Into<String>) -> Resource {
        self.resource(Entry::at(path))
    }
    pub fn bytes(&self, name: &str, bytes: Vec<u8>) -> Resource {
        let mut resource = self.path(name);
        resource.entry.size = Some(bytes.len() as u64);
        resource.data = Some(bytes.into());
        resource
    }
    async fn picker(&self, method: &str, options: &Picker) -> Result<Vec<Resource>> {
        if let Some(name) = &options.suggested_name {
            validate_name(name)?;
        }
        let mut request = serde_json::to_value(options)?;
        request["op"] = method.into();
        let entries: Vec<Entry> = serde_json::from_value(self.host.call(request).await?)?;
        Ok(entries.into_iter().map(|e| self.resource(e)).collect())
    }
    pub async fn open(&self, options: &Picker) -> Result<Option<Resource>> {
        self.picker(
            "open",
            &Picker {
                multiple: false,
                ..options.clone()
            },
        )
        .await
        .map(|v| v.into_iter().next())
    }
    pub async fn open_files(&self, options: &Picker) -> Result<Vec<Resource>> {
        self.picker(
            "open",
            &Picker {
                multiple: true,
                ..options.clone()
            },
        )
        .await
    }
    pub async fn directories(&self, options: &Picker) -> Result<Vec<Resource>> {
        self.picker("directory", options).await
    }
    pub async fn directory(&self, options: &Picker) -> Result<Option<Resource>> {
        self.directories(&Picker {
            multiple: false,
            ..options.clone()
        })
        .await
        .map(|v| v.into_iter().next())
    }
    pub async fn save_location(&self, options: &Picker) -> Result<Option<Resource>> {
        self.picker("save", options)
            .await
            .map(|v| v.into_iter().next())
    }
    pub async fn restore(&self, bookmark: &str) -> Result<Resource> {
        let entry = serde_json::from_value(
            self.host
                .call(json!({"op":"restore","bookmark":bookmark}))
                .await?,
        )?;
        Ok(self.resource(entry))
    }
    pub async fn photo(&self, asset_id: &str) -> Result<Resource> {
        let entry = serde_json::from_value(
            self.host
                .call(json!({"op":"photo","asset":asset_id}))
                .await?,
        )?;
        Ok(self.resource(entry))
    }
}
fn validate_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && !matches!(name, "." | "..")
            && !name.ends_with([' ', '.'])
            && !name.contains(['/', '\\', ':', '\0'])
            && !name.chars().any(char::is_control),
        "invalid file name {name:?}"
    );
    let base = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    ensure!(
        !matches!(&*base, "NUL" | "AUX" | "PRN" | "CON")
            && !(base.len() == 4
                && (base.starts_with("COM") || base.starts_with("LPT"))
                && base.ends_with(|c: char| c.is_ascii_digit())),
        "reserved file name"
    );
    Ok(())
}
async fn io<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        blocking::unblock(f).await
    }
    #[cfg(target_arch = "wasm32")]
    {
        f()
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn stat(path: &Path) -> Result<Entry> {
    let meta = path.symlink_metadata()?;
    ensure!(meta.is_dir() || meta.is_file(), "unsupported file type");
    let mut e = Entry::at(path.to_str().context("path is not UTF-8")?);
    e.size = meta.is_file().then_some(meta.len());
    e.modified = meta
        .modified()
        .ok()
        .and_then(|v| v.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|v| v.as_millis() as u64);
    e.directory = meta.is_dir();
    Ok(e)
}
impl Resource {
    fn remote(&self) -> bool {
        cfg!(target_arch = "wasm32") || self.entry.path.contains("://")
    }
    async fn invoke(&self, op: &str, mut args: Value) -> Result<Value> {
        args["op"] = op.into();
        args["path"] = self.entry.path.clone().into();
        Ok(self.manager.host.call(args).await?)
    }
    pub async fn metadata(&self) -> Result<Entry> {
        if self.data.is_some() {
            return Ok(self.entry.clone());
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !self.remote() {
            let p = self.entry.path.clone();
            return io(move || stat(Path::new(&p))).await;
        }
        Ok(serde_json::from_value(
            self.invoke("stat", json!({})).await?,
        )?)
    }
    pub async fn exists(&self) -> bool {
        self.metadata().await.is_ok()
    }
    pub async fn can_read(&self) -> bool {
        if self.entry.directory {
            self.list().await.is_ok()
        } else {
            self.read_range(0, 1).await.is_ok()
        }
    }
    pub async fn read_range(&self, offset: u64, count: usize) -> Result<Vec<u8>> {
        ensure!(
            offset.checked_add(count as u64).is_some(),
            "invalid byte range"
        );
        if let Some(data) = &self.data {
            let start = usize::try_from(offset)
                .unwrap_or(usize::MAX)
                .min(data.len());
            return Ok(data[start..start.saturating_add(count).min(data.len())].to_vec());
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !self.remote() {
            let path = self.entry.path.clone();
            return io(move || {
                use std::io::{Read, Seek, SeekFrom};
                let mut f = std::fs::File::open(path)?;
                f.seek(SeekFrom::Start(offset))?;
                let mut out = Vec::new();
                f.take(count as u64).read_to_end(&mut out)?;
                Ok(out)
            })
            .await;
        }
        let mut data = Vec::new();
        while data.len() < count {
            let chunk = (count - data.len()).min(256 * 1024);
            let (_, part) = self
                .manager
                .host
                .transfer(
                    json!({"op":"read","path":self.entry.path,
                    "offset":offset+data.len() as u64,"count":chunk}),
                    &[],
                )
                .await?;
            ensure!(part.len() <= chunk, "invalid provider range");
            if part.is_empty() {
                break;
            }
            data.extend_from_slice(&part);
        }
        Ok(data)
    }
    pub fn reader(&self, start: u64, end: Option<u64>) -> Result<Reader> {
        ensure!(end.is_none_or(|n| n >= start), "invalid byte range");
        Ok(Reader {
            file: self.clone(),
            position: start,
            end,
        })
    }
    pub async fn read(&self) -> Result<Vec<u8>> {
        let mut reader = self.reader(0, None)?;
        let mut data = Vec::new();
        while let Some(chunk) = reader.next().await? {
            data.try_reserve(chunk.len())?;
            data.extend(chunk)
        }
        Ok(data)
    }
    pub async fn text(&self) -> Result<String> {
        Ok(String::from_utf8(self.read().await?)?)
    }
    pub async fn save_to(&self, destination: &Resource) -> Result<()> {
        ensure!(
            destination.data.is_none(),
            "in-memory contents are immutable"
        );
        #[cfg(not(target_arch = "wasm32"))]
        if !destination.remote() {
            let path = std::path::PathBuf::from(&destination.entry.path);
            let mut file = io(move || {
                let parent = path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new("."));
                Ok(tempfile::NamedTempFile::new_in(parent)?)
            })
            .await?;
            let mut reader = self.reader(0, None)?;
            while let Some(data) = reader.next().await? {
                file = io(move || {
                    use std::io::Write;
                    file.write_all(&data)?;
                    Ok(file)
                })
                .await?;
            }
            let target = destination.entry.path.clone();
            return io(move || {
                file.as_file().sync_all()?;
                file.persist(target)?;
                Ok(())
            })
            .await;
        }
        if self.data.is_none()
            && cfg!(any(
                target_arch = "wasm32",
                target_os = "android",
                target_env = "ohos"
            ))
        {
            if self.entry.path == destination.entry.path {
                return Ok(());
            }
            self.invoke("copy", json!({"destination":destination.entry.path}))
                .await?;
            return Ok(());
        }
        destination.write(&self.read().await?).await
    }
    pub async fn write(&self, data: &[u8]) -> Result<()> {
        self.save(data, true).await
    }
    async fn save(&self, data: &[u8], overwrite: bool) -> Result<()> {
        ensure!(self.data.is_none(), "in-memory contents are immutable");
        #[cfg(not(target_arch = "wasm32"))]
        if !self.remote() {
            let path = std::path::PathBuf::from(&self.entry.path);
            let data = data.to_owned();
            return io(move || {
                use std::io::Write;
                let dir = path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new("."));
                let mut file = tempfile::NamedTempFile::new_in(dir)?;
                file.write_all(&data)?;
                file.as_file().sync_all()?;
                if overwrite {
                    file.persist(path)?;
                } else {
                    file.persist_noclobber(path)?;
                }
                Ok(())
            })
            .await;
        }
        self.manager
            .host
            .transfer(
                json!({"op":"write","path":self.entry.path,"overwrite":overwrite}),
                data,
            )
            .await?;
        Ok(())
    }
    pub async fn list(&self) -> Result<Vec<Resource>> {
        let mut list: Vec<Entry> = if self.remote() {
            serde_json::from_value(self.invoke("list", json!({})).await?)?
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let dir = self.entry.path.clone();
                io(move || {
                    let mut out = Vec::new();
                    for next in std::fs::read_dir(dir)? {
                        let path = next?.path();
                        if path.is_symlink() {
                            continue;
                        }
                        out.push(stat(&path)?);
                    }
                    Ok(out)
                })
                .await?
            }
            #[cfg(target_arch = "wasm32")]
            unreachable!()
        };
        list.sort_by(|a, b| b.directory.cmp(&a.directory).then(a.name.cmp(&b.name)));
        Ok(list.into_iter().map(|e| self.manager.resource(e)).collect())
    }
    pub async fn release(self) -> Result<()> {
        if self.data.is_none()
            && (self.remote() || cfg!(any(target_env = "ohos", target_vendor = "apple")))
        {
            self.invoke("release", json!({})).await?;
        }
        Ok(())
    }
    pub async fn reveal(&self) -> Result<()> {
        self.invoke("reveal", json!({})).await?;
        Ok(())
    }
    async fn child(&self, name: &str, directory: bool, create: bool) -> Result<Resource> {
        validate_name(name)?;
        if self.remote() {
            let e = self
                .invoke(
                    "child",
                    json!({"name":name,"directory":directory,"create":create}),
                )
                .await?;
            return Ok(self.manager.resource(serde_json::from_value(e)?));
        }
        #[cfg(target_arch = "wasm32")]
        {
            unreachable!()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = Path::new(&self.entry.path).join(name);
            ensure!(!path.is_symlink(), "workspace links are not followed");
            if directory && create {
                let p = path.clone();
                io(move || {
                    if !p.is_dir() {
                        std::fs::create_dir(&p)?;
                    }
                    Ok(())
                })
                .await?;
            }
            let mut r = self
                .manager
                .path(path.to_str().context("non-UTF-8 filename")?);
            r.entry.directory = directory;
            Ok(r)
        }
    }
}
pub struct Reader {
    file: Resource,
    position: u64,
    end: Option<u64>,
}
impl Reader {
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        let n = self
            .end
            .unwrap_or(u64::MAX)
            .saturating_sub(self.position)
            .min(256 * 1024) as usize;
        if n == 0 {
            return Ok(None);
        }
        let data = self.file.read_range(self.position, n).await?;
        self.position += data.len() as u64;
        Ok((!data.is_empty()).then_some(data))
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl FileManager {
    pub fn from_blob(&self, blob: &wasm_bindgen::JsValue) -> Result<Resource> {
        use wasm_bindgen::prelude::*;
        #[wasm_bindgen(module = "/platforms/web/index.js")]
        extern "C" {
            #[wasm_bindgen(catch,js_name=fromBlob)]
            fn register_blob(blob: &JsValue) -> Result<String, JsValue>;
        }
        Ok(self.resource(serde_json::from_str(
            &register_blob(blob).map_err(|_| anyhow::anyhow!("expected a File or Blob"))?,
        )?))
    }
}

/// A dedicated local subtree made available to Android's document picker.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SharedWorkspace {
    pub id: String,
    pub name: String,
    pub path: String,
}

impl FileManager {
    /// Checks whether the host declared the optional Android documents provider.
    pub async fn can_share_workspaces(&self) -> Result<bool> {
        if !cfg!(target_os = "android") {
            return Ok(false);
        }
        Ok(serde_json::from_value(
            self.host.call(json!({"op":"sharing"})).await?,
        )?)
    }
    pub async fn shared_workspaces(&self) -> Result<Vec<SharedWorkspace>> {
        ensure!(
            cfg!(target_os = "android"),
            "Android documents provider unavailable"
        );
        Ok(serde_json::from_value(
            self.host.call(json!({"op":"shared"})).await?,
        )?)
    }
    /// Replaces the entire set of shared folders. Pass an empty slice to stop sharing.
    pub async fn share_workspaces(&self, roots: &[SharedWorkspace], read_only: bool) -> Result<()> {
        ensure!(
            cfg!(target_os = "android"),
            "Android documents provider unavailable"
        );
        for root in roots {
            validate_name(&root.name)?;
            ensure!(
                !root.id.trim().is_empty() && Path::new(&root.path).is_absolute(),
                "Expected a unique id and an absolute path"
            );
        }
        self.host
            .call(json!({"op":"share","roots":roots,"readOnly":read_only}))
            .await?;
        Ok(())
    }
    /// Asks HarmonyOS for a public downloads folder.
    pub async fn request_download_directory(&self) -> Result<Option<Resource>> {
        ensure!(
            cfg!(target_env = "ohos"),
            "HarmonyOS download picker unavailable"
        );
        let value = self.host.call(json!({"op":"downloads"})).await?;
        Ok(serde_json::from_value::<Option<Entry>>(value)?.map(|item| self.resource(item)))
    }
    /// Returns the document directory when iOS Files sharing is enabled.
    pub async fn shared_documents(&self) -> Result<Option<Resource>> {
        if !cfg!(target_os = "ios") {
            return Ok(None);
        }
        let value = self.host.call(json!({"op":"sharedDocuments"})).await?;
        Ok(serde_json::from_value::<Option<Entry>>(value)?.map(|item| self.resource(item)))
    }
}
impl Resource {
    /// Revoke the selected provider grant without deleting the contents.
    /// On Apple platforms, also discard any saved copies of the bookmark.
    pub async fn revoke(self) -> Result<()> {
        if cfg!(any(target_os = "android", target_env = "ohos")) {
            let bookmark = self.entry.bookmark.as_ref().context("No saved grant")?;
            self.invoke("revoke", json!({"bookmark":bookmark})).await?;
            Ok(())
        } else {
            self.release().await
        }
    }
}
#[cfg(target_env = "ohos")]
pub mod cloud;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod transfer_tests {
    use super::*;

    #[test]
    fn remote_files_use_bounded_binary_reads_and_unencoded_writes() {
        use maui_plugin::host::testing::MockHost;
        let host = Rc::new(MockHost::default());
        let mut services = host.services();
        services.register_plugin("file_manager", register).unwrap();
        let files = services.get::<FileManager>().unwrap();
        let file = files.path("content://example/file");
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let size = 256 * 1024;
        let mut read = Box::pin(file.read_range(8, size + 3));
        for (offset, n) in [(8, size), (8 + size, 3)] {
            assert!(read.as_mut().poll(&mut cx).is_pending());
            let request = host.next().unwrap();
            assert_eq!(request.args[0]["op"], "read");
            assert_eq!(request.args[0]["offset"], offset);
            assert_eq!(request.args[0]["count"], n);
            assert!(request.take_bytes().unwrap().is_empty());
            assert!(request.reply_bytes(vec![255; n]));
        }
        assert!(
            matches!(read.as_mut().poll(&mut cx),std::task::Poll::Ready(Ok(data)) if data==vec![255;size+3])
        );
        let mut write = Box::pin(file.write(&[0, 255, 4]));
        assert!(write.as_mut().poll(&mut cx).is_pending());
        let request = host.next().unwrap();
        assert_eq!(request.args[0]["op"], "write");
        assert!(request.args[0].get("data").is_none());
        assert_eq!(request.take_bytes().unwrap(), [0, 255, 4]);
        assert!(request.reply(Ok(Value::Null)));
        assert!(matches!(
            write.as_mut().poll(&mut cx),
            std::task::Poll::Ready(Ok(()))
        ));
    }

    #[test]
    fn save_to_replaces_only_after_all_chunks_arrive() {
        futures_lite::future::block_on(async {
            let mut services = Services::default();
            register(&mut services).unwrap();
            let files = services.get::<FileManager>().unwrap();
            let folder = tempfile::tempdir().unwrap();
            let dest = folder.path().join("target.txt");
            let target = files.path(dest.to_string_lossy());
            let data = vec![b'x'; 3 * 1024 * 1024 + 5];
            files
                .bytes("large", data.clone())
                .save_to(&target)
                .await
                .unwrap();
            assert_eq!(std::fs::read(&dest).unwrap(), data);
            let missing = files.path(folder.path().join("absent").to_string_lossy());
            assert!(missing.save_to(&target).await.is_err());
            assert_eq!(std::fs::read(&dest).unwrap(), data);
            assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
        });
    }
}
