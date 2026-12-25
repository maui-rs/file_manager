use super::*;
pub async fn invoke(request: Value) -> Result<Value> {
    let op = request["op"].as_str().unwrap_or_default();
    if op == "reveal" {
        let path = request["path"].as_str().context("missing path")?;
        ensure!(
            Path::new(path).is_absolute() && Path::new(path).is_dir(),
            "Expected an absolute directory"
        );
        let mut child = std::process::Command::new(if cfg!(windows) {
            "explorer.exe"
        } else {
            "xdg-open"
        })
        .arg(path)
        .spawn()?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        return Ok(Value::Null);
    }
    let opts: Picker = serde_json::from_value(request.clone())?;
    let mut dialog = rfd::AsyncFileDialog::new();
    for group in opts.types {
        if !group.extensions.is_empty() {
            dialog = dialog.add_filter(group.label, &group.extensions)
        }
    }
    if let Some(name) = opts.suggested_name {
        dialog = dialog.set_file_name(name)
    }
    if let Some(dir) = opts.initial_directory {
        dialog = dialog.set_directory(dir)
    }
    if let Some(title) = opts.title {
        dialog = dialog.set_title(title)
    }
    let items = match (op, opts.multiple) {
        ("open", true) => dialog.pick_files().await.unwrap_or_default(),
        ("open", false) => dialog.pick_file().await.into_iter().collect(),
        ("directory", true) => dialog.pick_folders().await.unwrap_or_default(),
        ("directory", false) => dialog.pick_folder().await.into_iter().collect(),
        ("save", _) => dialog.save_file().await.into_iter().collect(),
        _ => anyhow::bail!("operation unavailable on this desktop"),
    };
    let mut files = Vec::new();
    for item in items {
        let path = item.path();
        files.push(if op == "save" {
            Entry::at(path.to_str().context("invalid path")?)
        } else {
            stat(path)?
        });
    }
    Ok(json!(files))
}
