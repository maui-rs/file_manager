# File Manager

[English](https://github.com/maui-rs/file_manager/blob/main/README.md) · 简体中文

在 [MAUI](https://maui.rs) 中选择文件和目录、分段读取文件，通过 ZIP 导入或导出工作区。

## 开始使用

在 MAUI 项目目录下运行以下命令：

```sh
maui add file_manager
```

## 用法

在视图中通过 `cx.service` 取得插件服务。以下代码使用 MAUI 的应用上下文 `cx`。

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

用 `capabilities()` 检查目录选择、长期访问和云盘能力。需要下次启动时重新打开目录，可使用 `persistent_directory`。`Resource::save_to` 支持分段复制文件，浏览器中可在文件句柄间流式传输。释放浏览器目录时会一并释放子项句柄。

## 平台与配置

支持 Android、iOS、macOS、tvOS、watchOS、Windows、Linux、FreeBSD、鸿蒙、Web 和微信小程序。

取消单选时返回 `None`。多选使用 `open_files`，选择目录使用 `directory`，选择保存位置使用 `save_location`。`Resource` 可表示本地路径、URI、Blob 或内存数据。大文件可通过 `reader` 分段读取。用完后调用 `release` 释放访问资源。

通过目录创建 `Workspace`，用 `entries` 递归列出文件，`export_zip` 导出时保留空目录。通过 `Archive::inspect` 预览并选择压缩包内容。先用 `conflicts` 检查冲突，只将用户确认覆盖的路径传给 `import`。

默认启用的 `ui` 功能提供文件浏览组件 `Browser`。`Browser::default()` 由用户选择目录，`Browser::new(workspace)` 只浏览指定工作区。使用 `Browser::with_workspaces(roots)` 可在多个工作区之间切换，每个工作区需使用独立的 ID。应用负责释放传入的目录授权。

- Android 使用系统文档选择器，请通过 `Resource` 访问内容 URI。
- macOS 沙箱应用需要启用用户所选文件的访问权限。iOS 和 macOS 支持安全作用域书签及 PhotoKit 资源，访问照片需声明用途。tvOS 和 watchOS 仅支持沙箱内文件。
- 需要跨启动访问时，在支持的平台设置 `Picker::persistent`，保存 `entry.bookmark` 并在下次启动时调用 `restore`。鸿蒙持久化目录授权需要 `ohos.permission.FILE_ACCESS_PERSIST`。
- Windows、Linux 和 FreeBSD 使用系统或桌面门户对话框。Web 通过 File、Blob 和浏览器存储接口访问文件，选择目录需要支持该能力的安全上下文。微信小程序可选择聊天附件，保存到应用沙箱。

### 在系统文件管理器中共享工作区

Android 在应用的 AndroidManifest.xml 的 `<application>` 中添加以下声明，保留系统权限和应用 ID 后缀。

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

调用 `share_workspaces(&roots, true)` 只读共享专用子目录。传入空列表可停止共享，`shared_workspaces` 可列出当前共享项。

iOS 在 Info.plist 中启用 `UIFileSharingEnabled` 和 `LSSupportsOpeningDocumentsInPlace` 后，可用 `shared_documents` 查询公开目录。

鸿蒙可通过 `request_download_directory` 请求公共下载目录。支持云盘的设备可通过 `cloud::folders` 列出同步目录，用 `SyncFolder` 注册、重命名、启停和注销同步目录。应用需事先取得相应的目录授权。

`release` 结束当前访问。Android 和鸿蒙使用 `revoke` 撤销已保存的目录授权。Apple 平台还需移除应用保存的书签。
