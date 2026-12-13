use std::collections::HashSet;

use launcher_api::{AppContent, ContentFile, PackSource, Project, ProjectSource};
use launcher_game::AiClientRules;
use launcher_install::{ContentPlan, DependencyState, Installer, Instance};
use serde::Serialize;
use serde_json::{json, Value};

use crate::{
    asked::{ContentChange, Site},
    launcher::{Launcher, Unanswered},
    permission::{Asking, Player, ToolArea},
};

/// How many changes one call may name.
pub(crate) const MOST_CHANGES: usize = 50;
const TOOL: &str = "content_change";
const NO_CHANGE: &str = "The call names no change.";

/// What a change an AI client asks for would do to the content of an instance, as the player is shown it before it runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ChangeShown {
    /// The name of the instance.
    pub instance: String,
    pub added: Vec<FileShown>,
    /// What the change needs and no source serves: the player downloads it from its page.
    pub not_added: Vec<ManualShown>,
    pub updated: Vec<UpdateShown>,
    pub switched_off: Vec<EntryShown>,
    pub switched_on: Vec<EntryShown>,
}

/// A file a change installs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct FileShown {
    pub name: String,
    pub author: Option<String>,
    pub icon_url: Option<String>,
    pub site: ProjectSource,
    pub file_name: String,
    pub size: u64,
    /// The name of the content that requires it, for a file that comes along.
    pub needed_by: Option<String>,
}

/// A file a change cannot install, with the page the player downloads it from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ManualShown {
    pub name: String,
    pub author: Option<String>,
    pub icon_url: Option<String>,
    pub file_name: String,
    pub page_url: String,
    /// The name of the content that requires it, for a file that would have come along.
    pub needed_by: Option<String>,
}

/// A file a change puts in the place of an installed one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct UpdateShown {
    pub name: String,
    pub author: Option<String>,
    pub icon_url: Option<String>,
    /// The name of the installed file.
    pub from: String,
    pub to: String,
    pub size: u64,
}

/// An installed file a change switches off or on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct EntryShown {
    pub name: String,
    pub author: Option<String>,
    pub icon_url: Option<String>,
    pub file_name: String,
}

struct Install {
    site: Site,
    plan: ContentPlan,
    chosen: Vec<String>,
}

struct Switch {
    path: String,
    enabled: bool,
}

#[derive(Default)]
struct Planned {
    installs: Vec<Install>,
    switches: Vec<Switch>,
    shown: ChangeShown,
    planned: HashSet<String>,
    unfit: Vec<String>,
    already_there: Vec<Value>,
    elsewhere: Vec<Value>,
}

fn key(source: &ProjectSource, project_id: &str) -> String {
    format!("{}:{project_id}", source.name())
}

fn file_name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl Planned {
    fn install(&mut self, site: Site, plan: ContentPlan) {
        let project = &plan.project;
        if !self.planned.insert(key(&project.source, &project.id)) {
            return;
        }
        let file = &plan.file;
        if file.download.url.is_none() {
            self.shown.not_added.push(manual(
                Some(project),
                &project.name,
                &file.file_name,
                &file.page_url,
                None,
            ));
            if let Some(same) = &plan.elsewhere {
                self.elsewhere.push(json!({
                    "name": project.name,
                    "site": same.source.name(),
                    "project_id": same.project_id,
                    "file_id": same.id,
                }));
            }
            return;
        }
        match &plan.replaces {
            Some(path) => self.shown.updated.push(UpdateShown {
                name: project.name.clone(),
                author: project.author.clone(),
                icon_url: project.icon_url.clone(),
                from: file_name_of(path).to_owned(),
                to: file.file_name.clone(),
                size: file.size,
            }),
            None => self.shown.added.push(added(project, file, None)),
        }
        let mut chosen = Vec::new();
        for dependency in plan.dependencies.iter().filter(|needed| needed.required) {
            let known = dependency.project.as_ref();
            let name = known.map_or(&dependency.project_id, |project| &project.name);
            match &dependency.state {
                DependencyState::Present { .. } => {}
                DependencyState::Unfit => self.unfit.push(name.clone()),
                DependencyState::Manual {
                    file_name,
                    page_url,
                } => {
                    if self
                        .planned
                        .insert(key(&file.source, &dependency.project_id))
                    {
                        let needed_by = Some(project.name.clone());
                        let row = manual(known, name, file_name, page_url, needed_by);
                        self.shown.not_added.push(row);
                    }
                }
                DependencyState::Install { file: needed } => {
                    chosen.push(dependency.project_id.clone());
                    let Some(known) = known else { continue };
                    if self
                        .planned
                        .insert(key(&needed.source, &dependency.project_id))
                    {
                        let row = added(known, needed, Some(project.name.clone()));
                        self.shown.added.push(row);
                    }
                }
            }
        }
        self.installs.push(Install { site, plan, chosen });
    }

    fn changes_nothing(&self) -> bool {
        self.installs.is_empty() && self.switches.is_empty()
    }

    fn left_out(&self) -> Value {
        let manual: Vec<Value> = self
            .shown
            .not_added
            .iter()
            .map(|file| {
                json!({
                    "name": file.name,
                    "file_name": file.file_name,
                    "page_url": file.page_url,
                    "why": "No site serves this file to a launcher. The player downloads it from its page into the instance.",
                })
            })
            .collect();
        json!({
            "not_added": manual,
            "already_there": self.already_there,
            "same_file_elsewhere": self.elsewhere,
            "required_but_unavailable": self.unfit,
        })
    }
}

fn added(project: &Project, file: &ContentFile, needed_by: Option<String>) -> FileShown {
    FileShown {
        name: project.name.clone(),
        author: project.author.clone(),
        icon_url: project.icon_url.clone(),
        site: file.source.clone(),
        file_name: file.file_name.clone(),
        size: file.size,
        needed_by,
    }
}

fn manual(
    project: Option<&Project>,
    name: &str,
    file_name: &str,
    page_url: &str,
    needed_by: Option<String>,
) -> ManualShown {
    ManualShown {
        name: name.to_owned(),
        author: project.and_then(|project| project.author.clone()),
        icon_url: project.and_then(|project| project.icon_url.clone()),
        file_name: file_name.to_owned(),
        page_url: page_url.to_owned(),
        needed_by,
    }
}

fn joined(mut told: Value, more: Value) -> Value {
    if let (Value::Object(told), Value::Object(more)) = (&mut told, more) {
        told.extend(more);
    }
    told
}

impl<A: PackSource + AppContent, P: Player> Launcher<'_, A, P> {
    /// Changes the content of an instance as a call asks: works the change out, has the player allow it as far as their permission says, and runs exactly what was worked out. Nothing is changed by a call the launcher's own checks refuse, the player does not allow, or whose plan no longer holds when it runs.
    pub(crate) async fn content_changed(
        &self,
        change: ContentChange,
        rules: &AiClientRules,
    ) -> Result<Value, Unanswered> {
        let named = change.add.len()
            + change.update.len()
            + change.switch_off.len()
            + change.switch_on.len();
        if named == 0 {
            return Err(Unanswered(NO_CHANGE.to_owned()));
        }
        if named > MOST_CHANGES {
            return Err(Unanswered(format!(
                "A call names {MOST_CHANGES} changes at most, this one names {named}. Make it several calls."
            )));
        }
        let may_change = || {
            self.game
                .instance_if_content_may_change(&change.instance, self.instances)
        };
        let instance = may_change().await?;
        let installer = self.installers.of(&instance);
        let planned = Box::pin(self.planned(&instance, &installer, &change)).await?;
        if planned.changes_nothing() {
            return Ok(joined(json!({ "changed": false }), planned.left_out()));
        }
        let asking = Asking {
            area: ToolArea::Instances,
            change: Some(planned.shown.clone()),
        };
        if let Some(refusal) = self.refusal_of(TOOL, asking, rules).await {
            return Err(Unanswered(refusal.to_owned()));
        }
        // The plan may have waited for the player for minutes: the game can have started since.
        may_change().await?;
        Ok(Box::pin(self.carried_out(&installer, &planned)).await)
    }

    async fn planned(
        &self,
        instance: &Instance,
        installer: &Installer,
        change: &ContentChange,
    ) -> Result<Planned, Unanswered> {
        let mut planned = Planned::default();
        planned.shown.instance.clone_from(&instance.name);
        let level = self.settings.release_level().await;
        let mut plans = Vec::new();
        for added in &change.add {
            let site = self.asking(added.site);
            let adding = installer.adding();
            let plan = match &added.file_id {
                Some(file) => adding.content_plan(&site, file, None).await?,
                None => {
                    let project = &added.project_id;
                    adding.content_plan_newest(&site, project, level).await?
                }
            };
            if plan.project.id != added.project_id {
                return Err(Unanswered(format!(
                    "The file {} belongs to the project {}, not to {}.",
                    plan.file.id, plan.project.id, added.project_id
                )));
            }
            plans.push((added.site, plan));
        }
        if !change.update.is_empty() {
            let updates = installer
                .manage()
                .content_updates_of_both(&self.curseforge(), self.modrinth, false, level)
                .await?;
            for path in &change.update {
                let offered = updates.updates.iter().find(|row| row.update.path == *path);
                let site = offered.and_then(|row| Some((row, Site::of(&row.source)?)));
                let Some((row, site)) = site else {
                    return Err(Unanswered(format!(
                        "{path} has no update on offer. content_updates lists the files that have one."
                    )));
                };
                let newest = &row.update.newest.file_id;
                let source = self.asking(site);
                let plan = installer.adding().content_plan(&source, newest, None);
                plans.push((site, plan.await?));
            }
        }
        for (site, mut plan) in plans {
            if installer.adding().is_in_place(&plan).await {
                planned.already_there.push(json!({
                    "name": plan.project.name,
                    "path": plan.replaces,
                }));
                continue;
            }
            plan.look_elsewhere(self.modrinth).await;
            planned.install(site, plan);
        }

        let switched = [(&change.switch_off, false), (&change.switch_on, true)];
        if switched.iter().any(|(paths, _)| !paths.is_empty()) {
            let curseforge = self.curseforge();
            let listing = installer.listing();
            let contents = listing.contents(self.app, self.modrinth, &curseforge, false);
            let contents = Box::pin(contents).await?;
            for (paths, enabled) in switched {
                for path in paths {
                    let held = contents.items.iter().find(|item| item.entry.path == *path);
                    let Some(item) = held else {
                        return Err(Unanswered(format!(
                            "The instance holds no file at {path}. instance_contents lists what it holds."
                        )));
                    };
                    if item.entry.enabled == enabled {
                        continue;
                    }
                    let row = EntryShown {
                        name: item.title.clone(),
                        author: item.author.clone(),
                        icon_url: item.icon_url.clone(),
                        file_name: item.entry.name.clone(),
                    };
                    let shown = &mut planned.shown;
                    let rows = match enabled {
                        true => &mut shown.switched_on,
                        false => &mut shown.switched_off,
                    };
                    rows.push(row);
                    planned.switches.push(Switch {
                        path: path.clone(),
                        enabled,
                    });
                }
            }
        }
        Ok(planned)
    }

    // A part that fails does not stop the ones after it: each is told as done or as failed.
    async fn carried_out(&self, installer: &Installer, planned: &Planned) -> Value {
        let mut installed = Vec::new();
        let mut already_there = Vec::new();
        let mut switched_off = Vec::new();
        let mut switched_on = Vec::new();
        let mut failed = Vec::new();
        for install in &planned.installs {
            let name = &install.plan.project.name;
            let site = self.asking(install.site);
            let adding = installer.adding();
            let done = adding.content_install_as_shown(&site, &install.plan, &install.chosen);
            match done.await {
                Ok(done) => {
                    log::info!("an AI client installed {name}: {:?}", done.installed);
                    installed.extend(done.installed);
                    already_there.extend(done.skipped);
                }
                Err(error) => {
                    log::warn!("an AI client could not install {name}: {error}");
                    failed.push(json!({ "what": name, "why": error.to_string() }));
                }
            }
        }
        for switch in &planned.switches {
            let Switch { path, enabled } = switch;
            match installer.manage().content_switch(path, *enabled).await {
                Ok(()) => {
                    log::info!("an AI client switched {path} to enabled = {enabled}");
                    match enabled {
                        true => switched_on.push(path),
                        false => switched_off.push(path),
                    }
                }
                Err(error) => {
                    log::warn!("an AI client could not switch {path}: {error}");
                    failed.push(json!({ "what": path, "why": error.to_string() }));
                }
            }
        }
        let done = json!({
            "changed": true,
            "installed": installed,
            "left_out_as_already_there": already_there,
            "switched_off": switched_off,
            "switched_on": switched_on,
            "failed": failed,
        });
        joined(done, planned.left_out())
    }
}

#[cfg(test)]
mod tests {
    use launcher_api::PackFolder;
    use launcher_install::PlannedDependency;

    use super::*;

    fn project(id: &str) -> Project {
        serde_json::from_value(json!({
            "source": "modrinth",
            "id": id,
            "slug": id,
            "kind": "mod",
            "name": format!("Project {id}"),
            "summary": null,
            "author": "someone",
            "iconUrl": null,
            "url": format!("https://site.example/{id}"),
        }))
        .unwrap()
    }

    fn file(project: &str, served: bool) -> ContentFile {
        let url = served.then(|| format!("https://site.example/{project}.jar"));
        serde_json::from_value(json!({
            "source": "modrinth",
            "projectId": project,
            "id": format!("{project}-v1"),
            "fileName": format!("{project}.jar"),
            "size": 10,
            "sha1": "0".repeat(40),
            "pageUrl": format!("https://site.example/{project}/files"),
            "download": { "servedBy": "modrinth", "url": url },
            "displayName": project,
            "releaseType": "release",
            "publishedAt": null,
            "gameVersions": [],
            "loaders": [],
            "dependencies": [],
        }))
        .unwrap()
    }

    fn needed(id: &str, required: bool, state: DependencyState) -> PlannedDependency {
        PlannedDependency {
            project_id: id.to_owned(),
            project: Some(project(id)),
            required,
            state,
        }
    }

    fn install(id: &str) -> DependencyState {
        DependencyState::Install {
            file: Box::new(file(id, true)),
        }
    }

    fn plan(id: &str, served: bool, dependencies: Vec<PlannedDependency>) -> ContentPlan {
        ContentPlan {
            file: file(id, served),
            project: project(id),
            folder: PackFolder::Mods,
            replaces: None,
            dependencies,
            elsewhere: None,
        }
    }

    fn names(rows: &[FileShown]) -> Vec<(&str, Option<&str>)> {
        rows.iter()
            .map(|row| (row.file_name.as_str(), row.needed_by.as_deref()))
            .collect()
    }

    #[test]
    fn a_plan_brings_what_it_requires_once_and_nothing_that_is_only_useful() {
        let mut planned = Planned::default();
        let manual = DependencyState::Manual {
            file_name: "blocked.jar".to_owned(),
            page_url: "https://site.example/blocked".to_owned(),
        };
        let present = DependencyState::Present {
            path: "mods/here.jar".to_owned(),
        };
        let first = vec![
            needed("library", true, install("library")),
            needed("extra", false, install("extra")),
            needed("blocked", true, manual),
            needed("here", true, present),
            needed("nowhere", true, DependencyState::Unfit),
        ];
        planned.install(Site::Modrinth, plan("first", true, first));
        let second = vec![needed("library", true, install("library"))];
        planned.install(Site::Modrinth, plan("second", true, second));
        planned.install(Site::Modrinth, plan("library", true, Vec::new()));

        assert_eq!(
            names(&planned.shown.added),
            [
                ("first.jar", None),
                ("library.jar", Some("Project first")),
                ("second.jar", None),
            ]
        );
        assert_eq!(planned.installs.len(), 2);
        assert_eq!(planned.installs[0].chosen, ["library"]);
        assert_eq!(planned.installs[1].chosen, ["library"]);
        assert_eq!(planned.shown.not_added.len(), 1);
        assert_eq!(planned.shown.not_added[0].file_name, "blocked.jar");
        assert_eq!(planned.unfit, ["Project nowhere"]);
    }

    #[test]
    fn a_file_in_the_place_of_another_is_an_update_and_a_file_nobody_serves_changes_nothing() {
        let mut planned = Planned::default();
        let mut newer = plan("held", true, Vec::new());
        newer.replaces = Some("mods/held-old.jar".to_owned());
        planned.install(Site::Modrinth, newer);
        let mut blocked = plan(
            "blocked",
            false,
            vec![needed("library", true, install("library"))],
        );
        blocked.elsewhere = Some(file("twin", true));
        planned.install(Site::Curseforge, blocked);

        let shown = &planned.shown;
        assert!(shown.added.is_empty());
        assert_eq!(shown.updated.len(), 1);
        assert_eq!(shown.updated[0].from, "held-old.jar");
        assert_eq!(shown.updated[0].to, "held.jar");
        assert_eq!(
            shown.not_added[0].page_url,
            "https://site.example/blocked/files"
        );
        assert_eq!(planned.installs.len(), 1);
        let left_out = planned.left_out();
        assert_eq!(left_out["not_added"][0]["name"], "Project blocked");
        assert_eq!(left_out["same_file_elsewhere"][0]["file_id"], "twin-v1");

        let mut nothing = Planned::default();
        assert!(nothing.changes_nothing());
        nothing.install(Site::Modrinth, plan("blocked", false, Vec::new()));
        assert!(nothing.changes_nothing());
    }
}
