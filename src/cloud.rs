//! HarmonyOS Cloud Disk sync roots. The OS checks both device support and folder grants.
use anyhow::{Result, ensure};
use std::ffi::{CString, c_void};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncFolder {
    pub path: String,
    pub alias: String,
    pub display_name_resource: u32,
    pub active: bool,
}
type Visitor = unsafe extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize, u32, bool);
unsafe extern "C" {
    fn maui_file_manager_cloud(
        op: i32,
        path: *mut u8,
        path_len: usize,
        alias: *mut u8,
        alias_len: usize,
        resource: u32,
        active: bool,
        visit: Visitor,
        context: *mut c_void,
    ) -> i32;
}
unsafe extern "C" fn add(
    out: *mut c_void,
    path: *const u8,
    len: usize,
    alias: *const u8,
    size: usize,
    resource: u32,
    active: bool,
) {
    let copy = |p: *const u8, n: usize| {
        if p.is_null() {
            return String::new();
        }
        // SAFETY: the NDK owns these two buffers for the duration of this synchronous callback.
        String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(p, n) }).into_owned()
    };
    // SAFETY: call passes an exclusive pointer, used only here before the native call returns.
    unsafe { &mut *out.cast::<Vec<SyncFolder>>() }.push(SyncFolder {
        path: copy(path, len),
        alias: copy(alias, size),
        display_name_resource: resource,
        active,
    });
}
pub(super) async fn available() -> bool {
    call(5, SyncFolder::default()).await.is_ok()
}
async fn call(op: i32, item: SyncFolder) -> Result<Vec<SyncFolder>> {
    super::io(move || {
        ensure!(
            matches!(op, 0 | 5) || std::path::Path::new(&item.path).is_absolute(),
            "Expected an absolute sync folder"
        );
        let mut path = CString::new(item.path)?.into_bytes_with_nul();
        let mut alias = CString::new(item.alias)?.into_bytes_with_nul();
        let mut roots: Vec<SyncFolder> = vec![];
        // SAFETY: the C++ shim borrows the strings and visitor context synchronously.
        let code = unsafe {
            maui_file_manager_cloud(
                op,
                path.as_mut_ptr(),
                path.len() - 1,
                alias.as_mut_ptr(),
                alias.len() - 1,
                item.display_name_resource,
                item.active,
                add,
                (&raw mut roots).cast(),
            )
        };
        ensure!(code == 0, "HarmonyOS Cloud Disk error {code}");
        Ok(roots)
    })
    .await
}
pub async fn folders() -> Result<Vec<SyncFolder>> {
    call(0, SyncFolder::default()).await
}
impl SyncFolder {
    pub async fn register(&self) -> Result<()> {
        call(1, self.clone()).await?;
        Ok(())
    }
    pub async fn rename(&self, alias: &str) -> Result<()> {
        call(
            2,
            Self {
                alias: alias.into(),
                ..self.clone()
            },
        )
        .await?;
        Ok(())
    }
    pub async fn unregister(&self) -> Result<()> {
        call(3, self.clone()).await?;
        Ok(())
    }
    pub async fn set_active(&self, active: bool) -> Result<()> {
        call(
            4,
            Self {
                active,
                ..self.clone()
            },
        )
        .await?;
        Ok(())
    }
}
