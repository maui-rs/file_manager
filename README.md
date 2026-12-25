# File Manager

English · [简体中文](https://github.com/maui-rs/file_manager/blob/main/README-ZH.md)

Pick files and folders, stream provider-backed content and transfer workspace files with ZIP archives in [MAUI](https://maui.rs).

## Getting started

Run this command in your MAUI project directory.

```sh
maui add file_manager
```

## Usage

Use `cx.service` in a MAUI view to obtain the plugin service. The snippet uses the application context `cx`.

```rust
use file_manager::{FileManager, Picker, TypeGroup};

let files = cx.service::<FileManager>().expect("file_manager");
let options = Picker {
    types: vec![TypeGroup::extensions("Text", &["txt", "md"])],
    ..Default::default()
};
if let Some(file) = files.open(&options).await? {
    let preview = file.read_range(0, 4096).await;
    file.release().await?;
    println!("{} bytes", preview?.len());
}
```

Check `capabilities()` before offering folder selection, persistent access or Cloud Disk controls. Use `persistent_directory` for a folder that can be reopened later. `Resource::save_to` copies a file in chunks or streams it between browser handles. Releasing a browser folder also releases its child handles.

## Platforms and configuration

This plugin supports Android, iOS, macOS, tvOS, watchOS, Windows, Linux, FreeBSD, HarmonyOS, Web and WeChat Mini Programs.

Cancelling a single selection returns `None`. Use `open_files` for multiple files, `directory` for a folder and `save_location` to choose a destination. A `Resource` can represent a path, URI, Blob or in-memory bytes. `reader` reads ranges in chunks. Call `release` when you finish using a selection.

Open a `Workspace` at a directory. `entries` can list a subtree, `export_zip` includes empty folders and `Archive::inspect` lets users select entries before extraction. Use `conflicts` to collect existing file names and pass only confirmed paths to `import`.

The default `ui` feature provides a MAUI workspace view. Use `Browser::default()` to let users choose a folder, `Browser::new(workspace)` for one fixed workspace or `Browser::with_workspaces(roots)` to switch among several. Each workspace needs a unique ID. Your app retains responsibility for releasing access to the roots it supplies.

- Android uses the system document picker. Treat a content URI as a provider handle.
- On macOS enable user-selected file access for sandboxed apps. iOS and macOS support security-scoped bookmarks and PhotoKit assets. Photo access requires a purpose string. tvOS and watchOS are limited to sandbox files.
- Set `Picker::persistent` for a durable grant where supported. Save `entry.bookmark` and call `restore` on the next launch. HarmonyOS folder persistence requires `ohos.permission.FILE_ACCESS_PERSIST`.
- Windows, Linux and FreeBSD use native or portal dialogs. Web uses File, Blob and browser storage APIs. Folder selection requires a compatible secure browser context. WeChat selects message attachments and saves in the app sandbox.

### Share a workspace with the system file manager

On Android, add this provider inside `<application>` in AndroidManifest.xml. Keep the system permission and the application ID suffix.

```xml
<provider
    android:name="rs.maui.file_manager.WorkspaceDocumentsProvider"
    android:authorities="${applicationId}.file_manager.documents"
    android:exported="true"
    android:permission="android.permission.MANAGE_DOCUMENTS"
    android:grantUriPermissions="true">
    <intent-filter>
        <action android:name="android.content.action.DOCUMENTS_PROVIDER" />
    </intent-filter>
</provider>
```

Use `share_workspaces(&roots, true)` to share dedicated subdirectories as read-only. Pass an empty list to stop sharing and call `shared_workspaces` to list the registered folders.

On iOS, enable `UIFileSharingEnabled` and `LSSupportsOpeningDocumentsInPlace` in Info.plist. Call `shared_documents` to locate the public directory.

On HarmonyOS, request a public download folder with `request_download_directory`. On devices with Cloud Disk, list sync folders with `cloud::folders`. Use `SyncFolder` to register, rename, activate, deactivate or unregister folders after obtaining access.

Call `release` to end the current access. On Android and HarmonyOS, `revoke` removes a saved grant. On Apple platforms also delete any stored bookmarks.
