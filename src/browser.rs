//! A compact workspace browser. The model can also be used without MAUI's UI feature.
use super::{Archive, FileManager, Picker, Resource, TypeGroup, Workspace, io};
use anyhow::{Context as _, Result, ensure};
use maui::{FontWeight, Window, div, prelude::*, px, rgb};
use std::collections::BTreeSet;
use std::rc::Rc;

#[derive(Default)]
pub struct Browser {
    model: Model,
    roots: Vec<Workspace>,
    initial_load: bool,
    busy: bool,
    message: String,
}

#[derive(Default, Clone)]
struct Model {
    root: Option<Workspace>,
    path: String,
    rows: Vec<(String, Resource)>,
    archive: Option<Rc<Archive>>,
    selected: BTreeSet<String>,
    conflicts: Option<BTreeSet<String>>,
    incoming: Vec<Resource>,
}
#[derive(Clone)]
enum Action {
    Browse,
    Switch(Workspace),
    Enter(String),
    CreateDirectory,
    ImportFiles,
    ImportArchive,
    Export,
    ExportFile(Resource),
    Apply,
    Cancel,
    Toggle(String),
}
fn key(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.into()
    } else {
        format!("{dir}/{name}")
    }
}
impl Model {
    async fn select_root(&mut self, root: Workspace) -> Result<String> {
        let rows = root.entries("", false).await?;
        self.root = Some(root);
        self.rows = rows;
        self.path.clear();
        self.clear();
        Ok(format!("{} items", self.rows.len()))
    }

    fn clear(&mut self) {
        self.archive = None;
        self.selected.clear();
        self.conflicts = None;
        self.incoming.clear()
    }
    async fn run(&mut self, api: &FileManager, action: Action) -> Result<String> {
        if let Action::Switch(root) = action {
            return self.select_root(root).await;
        }
        if matches!(action, Action::Browse) {
            let Some(dir) = api.directory(&Picker::default()).await? else {
                return Ok("Cancelled".into());
            };
            let w = Workspace::new("folder", dir.entry.name.clone(), dir.clone());
            let old = self.root.clone();
            let result = self.select_root(w).await;
            if result.is_err() {
                dir.release().await?;
            } else if let Some(old) = old {
                old.root.release().await?;
            }
            return result;
        }
        let w = self.root.clone().context("Choose a folder first")?;
        let message = match action {
            Action::Enter(path) => {
                self.rows = w.entries(&path, false).await?;
                self.path = path;
                return Ok(format!("{} items", self.rows.len()));
            }
            Action::CreateDirectory => {
                let mut name = "New Folder".to_owned();
                for n in 2.. {
                    if w.find(&key(&self.path, &name)).await?.is_none() {
                        break;
                    }
                    name = format!("New Folder {n}");
                }
                w.create_directory(&key(&self.path, &name)).await?;
                format!("Created {name}")
            }
            Action::ImportArchive => {
                let options = Picker {
                    types: vec![TypeGroup::extensions("ZIP", &["zip"])],
                    ..Default::default()
                };
                let Some(zip) = api.open(&options).await? else {
                    return Ok("Cancelled".into());
                };
                let data = zip.read().await;
                zip.release().await?;
                let archive = io(move || Archive::inspect(data?)).await?;
                self.selected = archive
                    .items()
                    .iter()
                    .filter(|i| !i.directory)
                    .map(|i| i.path.clone())
                    .collect();
                self.archive = Some(Rc::new(archive));
                return Ok("Select files to extract".into());
            }
            Action::ImportFiles => {
                self.incoming = api.open_files(&Picker::default()).await?;
                if self.incoming.is_empty() {
                    return Ok("Cancelled".into());
                }
                return Ok(format!("Ready to import {} files", self.incoming.len()));
            }
            Action::Toggle(path) => {
                self.conflicts = None;
                if !self.selected.remove(&path) {
                    self.selected.insert(path);
                }
                return Ok(format!("{} selected", self.selected.len()));
            }
            Action::Apply => {
                let mut collisions = BTreeSet::new();
                if let Some(archive) = &self.archive {
                    ensure!(!self.selected.is_empty(), "Select a file first");
                    collisions = archive
                        .conflicts(&w, &self.path, "", &self.selected)
                        .await?;
                } else {
                    for f in &self.incoming {
                        let path = key(&self.path, &f.entry.name);
                        if w.find(&path).await?.is_some() {
                            collisions.insert(path);
                        }
                    }
                }
                if !collisions.is_empty() && self.conflicts.as_ref() != Some(&collisions) {
                    let message = format!(
                        "Replace {} existing files? {}",
                        collisions.len(),
                        collisions.iter().cloned().collect::<Vec<_>>().join(", ")
                    );
                    self.conflicts = Some(collisions);
                    return Ok(message);
                }
                let count = if let Some(a) = &self.archive {
                    a.import(&w, &self.path, "", &self.selected, &collisions)
                        .await?
                } else {
                    w.import_files(&self.path, &self.incoming, &collisions)
                        .await?
                };
                for f in self.incoming.drain(..) {
                    f.release().await?;
                }
                self.clear();
                format!("Imported {count} files")
            }
            Action::ExportFile(file) => {
                let options = Picker {
                    suggested_name: Some(file.entry.name.clone()),
                    ..Default::default()
                };
                let Some(dest) = api.save_location(&options).await? else {
                    return Ok("Cancelled".into());
                };
                let result = file.save_to(&dest).await;
                dest.release().await?;
                result?;
                format!("Exported {}", file.entry.name)
            }
            Action::Export => {
                let options = Picker {
                    types: vec![TypeGroup::extensions("ZIP", &["zip"])],
                    suggested_name: Some("Files.zip".into()),
                    ..Default::default()
                };
                let Some(dest) = api.save_location(&options).await? else {
                    return Ok("Cancelled".into());
                };
                let result = match w.export_zip(&self.path).await {
                    Ok(data) => dest.write(&data).await,
                    Err(e) => Err(e),
                };
                dest.release().await?;
                result?;
                "Exported ZIP".to_owned()
            }
            Action::Cancel => {
                for f in self.incoming.drain(..) {
                    f.release().await?;
                }
                self.clear();
                "Cancelled".into()
            }
            Action::Browse | Action::Switch(_) => unreachable!(),
        };
        self.rows = w.entries(&self.path, false).await?;
        Ok(message)
    }
}
impl Browser {
    /// Browse a caller-owned workspace. The caller retains its access grant.
    pub fn new(workspace: Workspace) -> Self {
        Self {
            roots: vec![workspace.clone()],
            initial_load: true,
            model: Model {
                root: Some(workspace),
                ..Default::default()
            },
            ..Default::default()
        }
    }
    /// Limit browsing to the supplied roots. The first is selected initially.
    pub fn with_workspaces(roots: Vec<Workspace>) -> Result<Self> {
        let first = roots.first().context("Missing workspace")?;
        let mut ids = BTreeSet::new();
        ensure!(
            roots.iter().all(|w| !w.id.is_empty() && ids.insert(&w.id)),
            "Workspace IDs must be unique and nonempty"
        );
        let mut browser = Self::new(first.clone());
        browser.roots = roots;
        Ok(browser)
    }
    pub fn current(&self) -> Option<&Workspace> {
        self.model.root.as_ref()
    }
    fn start(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(api) = cx.service::<FileManager>() else {
            self.message = "File manager unavailable".into();
            cx.notify();
            return;
        };
        self.busy = true;
        cx.notify();
        let mut model = self.model.clone();
        cx.spawn(async move |this, cx| {
            let result = model.run(&api, action).await;
            let _ = this.update(cx, |view, cx| {
                view.model = model;
                view.busy = false;
                view.message = result.unwrap_or_else(|e| e.to_string());
                cx.notify()
            });
        })
        .detach()
    }
}
impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.initial_load) {
            self.start(Action::Enter(String::new()), cx);
        }
        let m = &self.model;
        let pending = m.archive.is_some() || !m.incoming.is_empty();
        let mut actions = if pending {
            vec![
                (
                    if m.conflicts.is_some() {
                        "Replace files"
                    } else {
                        "Import"
                    },
                    Action::Apply,
                ),
                ("Cancel", Action::Cancel),
            ]
        } else if self.roots.is_empty() {
            vec![("Choose folder", Action::Browse)]
        } else {
            Vec::new()
        };
        let mut title = "Files".to_owned();
        if let Some(root) = &m.root {
            title = key(&root.name, &m.path);
            if !pending {
                if !m.path.is_empty() {
                    actions.push((
                        "Up",
                        Action::Enter(m.path.rsplit_once('/').map_or("", |p| p.0).into()),
                    ))
                }
                actions.extend([
                    ("Refresh", Action::Enter(m.path.clone())),
                    ("New folder", Action::CreateDirectory),
                    ("Import files", Action::ImportFiles),
                    ("Open ZIP", Action::ImportArchive),
                    ("Export ZIP", Action::Export),
                ]);
            }
        }
        let mut toolbar = div().flex().flex_wrap().gap(px(8.));
        let mut switcher = div().flex().flex_wrap().gap(px(8.));
        if self.roots.len() > 1 && !pending {
            for (i, root) in self.roots.iter().enumerate() {
                let selected = m.root.as_ref().is_some_and(|w| w.id == root.id);
                let root = root.clone();
                switcher = switcher.child(
                    div()
                        .id(("workspace", i))
                        .rounded(px(18.))
                        .px(px(14.))
                        .py(px(9.))
                        .bg(rgb(if selected { 0x285acd } else { 0xffffff }))
                        .text_color(rgb(if selected { 0xffffff } else { 0x1f4298 }))
                        .cursor_pointer()
                        .child(root.name.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !selected {
                                this.start(Action::Switch(root.clone()), cx);
                            }
                        })),
                );
            }
        }
        for (i, (title, action)) in actions.into_iter().enumerate() {
            toolbar = toolbar.child(
                div()
                    .id(("command", i))
                    .bg(rgb(if i == 0 { 0x285acd } else { 0xe2eaff }))
                    .text_color(rgb(if i == 0 { 0xffffff } else { 0x1f4298 }))
                    .rounded(px(12.))
                    .px(px(14.))
                    .py(px(10.))
                    .cursor_pointer()
                    .child(title)
                    .on_click(cx.listener(move |this, _, _, cx| this.start(action.clone(), cx))),
            );
        }
        let mut rows = div().flex().flex_col().rounded(px(14.)).bg(rgb(0xffffff));
        if let Some(zip) = &m.archive {
            for (i, item) in zip.items().iter().enumerate().filter(|(_, i)| !i.directory) {
                let path = item.path.clone();
                rows = rows.child(
                    div()
                        .id(("entry", i))
                        .p(px(12.))
                        .cursor_pointer()
                        .child(format!(
                            "{}   {}",
                            if m.selected.contains(&path) {
                                "[x]"
                            } else {
                                "[ ]"
                            },
                            path
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.start(Action::Toggle(path.clone()), cx)
                        })),
                );
            }
        } else if pending {
            for f in &m.incoming {
                rows = rows.child(div().p(px(12.)).child(f.entry.name.clone()));
            }
        } else {
            for (i, (key, item)) in m.rows.iter().enumerate() {
                let label = item.entry.name.clone();
                if item.entry.directory {
                    let path = key.clone();
                    rows = rows.child(
                        div()
                            .id(("folder", i))
                            .p(px(12.))
                            .text_color(rgb(0x285acd))
                            .cursor_pointer()
                            .child(format!("{label}  /"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.start(Action::Enter(path.clone()), cx)
                            })),
                    );
                } else {
                    let file = item.clone();
                    rows = rows.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .p(px(12.))
                            .child(div().flex_1().child(label.clone()))
                            .child(
                                div()
                                    .id(("export-file", i))
                                    .role(maui::Role::Button)
                                    .aria_label(format!("Export {label}"))
                                    .focusable()
                                    .cursor_pointer()
                                    .text_color(rgb(0x285acd))
                                    .child("Export")
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.start(Action::ExportFile(file.clone()), cx)
                                    })),
                            ),
                    )
                }
            }
        }
        let safe = window.safe_area_padding();
        div()
            .id("file-browser")
            .size_full()
            .overflow_y_scroll()
            .p(px(24.))
            .pt(safe.top + px(24.))
            .pb(safe.bottom + px(24.))
            .pl(safe.left + px(24.))
            .pr(safe.right + px(24.))
            .bg(rgb(0xf5f7fc))
            .text_size(px(15.))
            .text_color(rgb(0x18243d))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .max_w(px(780.))
                    .mx_auto()
                    .mt(px(24.))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(26.))
                            .child(title),
                    )
                    .when(self.roots.len() > 1 && !pending, |view| {
                        view.child(switcher)
                    })
                    .child(toolbar)
                    .child(if self.busy {
                        "Working…".to_owned()
                    } else {
                        self.message.clone()
                    })
                    .child(rows),
            )
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn workspace_switch_resets_the_path_and_retains_the_previous_root_on_error() {
        futures_lite::future::block_on(async {
            let tmp = tempfile::tempdir().unwrap();
            let mut services = maui_plugin::Services::default();
            crate::register(&mut services).unwrap();
            let files = services.get::<FileManager>().unwrap();
            let root = |name: &str| {
                Workspace::new(
                    name,
                    name,
                    files.path(tmp.path().join(name).to_string_lossy()),
                )
            };
            let first = root("docs");
            let second = root("drafts");
            std::fs::create_dir_all(tmp.path().join("docs/src")).unwrap();
            std::fs::create_dir_all(tmp.path().join("drafts/notes")).unwrap();
            assert!(Browser::with_workspaces(vec![first.clone(), first.clone()]).is_err());
            let mut b = Browser::with_workspaces(vec![first, second.clone()]).unwrap();
            b.model
                .run(&files, Action::Enter("src".into()))
                .await
                .unwrap();
            b.model.run(&files, Action::Switch(second)).await.unwrap();
            assert!(b.model.path.is_empty());
            assert_eq!(b.model.rows[0].0, "notes");
            assert!(
                b.model
                    .run(&files, Action::Switch(root("missing")))
                    .await
                    .is_err()
            );
            assert_eq!(b.current().unwrap().id, "drafts");
        });
    }
}
