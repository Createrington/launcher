use std::{collections::HashMap, sync::Mutex, time::Duration};

use launcher_api::{
    ContentCategory, ContentFile, ContentFiles, ContentKind, ContentLinks, ContentPage,
    ContentProjectDetails, ContentQuery, ContentSearch, ContentTarget, FingerprintMatch, Project,
    ProjectHit, ProjectSource, ReleaseLevel, CONTENT_CATEGORIES_MAX, CONTENT_FINGERPRINTS_MAX,
};
use launcher_core::http::client_builder;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT};
use serde::{de::DeserializeOwned, Serialize};

use self::{
    projects::Remembered,
    raw::{
        class_of, file_of, loader_type, project_of, sort_field, Data, FileIds, Fingerprints, Page,
        RawCategoryEntry, RawFile, RawMatches, RawProject,
    },
};
use crate::{
    error::ContentError,
    key::KeyError,
    offered::CURSEFORGE_MOST_RESULTS,
    requests::{if_found, Requests, Rules},
    shared::{
        curseforge::{
            details_of, fingerprints_of, id_of, identified_of, ids_of, newest_of, not_found,
        },
        distinct, no_files, non_empty, nothing_found, pagination,
    },
    source::{
        ContentSource, HashedFile, IdentifiedFile, InstalledContent, NewestFile, PackFit,
        ProjectDetails,
    },
};

mod projects;
mod raw;

/// CurseForge's public API, which answers only with a key.
pub(crate) const CURSEFORGE_API: &str = "https://api.curseforge.com/v1";
const MINECRAFT: u32 = 432;
const KEY_HEADER: &str = "x-api-key";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const UNREACHABLE_HOLD: Duration = Duration::from_secs(30);
const MOST_RESULTS: u64 = CURSEFORGE_MOST_RESULTS as u64;
const BATCH: usize = 100;

/// CurseForge, asked directly with the player's own key. Answers in the same shape as through the app, with the same rules: only mods, resource packs, shaders and modpacks of Minecraft, a file the author blocks is manual, and a project is remembered for an hour.
pub struct CurseforgeApi {
    requests: Requests,
    projects: Mutex<HashMap<u64, Remembered>>,
}

fn page_size_within(page: ContentPage) -> u32 {
    let left = MOST_RESULTS.saturating_sub(page.offset());
    page.limit.min(u32::try_from(left).unwrap_or(u32::MAX))
}

impl CurseforgeApi {
    /// Asks the CurseForge API at `base_url` with this key. The key is sent with every request and kept nowhere else.
    pub(crate) fn at(base_url: &str, key: &str) -> Result<Self, KeyError> {
        if key.is_empty() || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(KeyError::Malformed);
        }
        let mut key = HeaderValue::from_str(key).map_err(|_| KeyError::Malformed)?;
        key.set_sensitive(true);
        let mut headers = HeaderMap::new();
        headers.insert(KEY_HEADER, key);
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        let http = client_builder()
            .timeout(REQUEST_TIMEOUT)
            .default_headers(headers)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(KeyError::Client)?;
        let rules = Rules {
            site: ProjectSource::Curseforge,
            name: "CurseForge",
            unreachable_hold: Some(UNREACHABLE_HOLD),
            names_its_window: false,
            has_key: true,
        };
        Ok(Self {
            requests: Requests::new(http, base_url, rules),
            projects: Mutex::new(HashMap::new()),
        })
    }

    /// Asks CurseForge the cheapest question that needs the key. `KeyRefused` when it does not accept the key.
    pub(crate) async fn check(&self) -> Result<(), ContentError> {
        self.get::<Data<serde::de::IgnoredAny>>(&format!("/games/{MINECRAFT}"), &[])
            .await?;
        Ok(())
    }

    async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<Option<T>, ContentError> {
        if_found(self.requests.get(path, query).await)
    }

    async fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
    ) -> Result<Option<T>, ContentError> {
        if_found(self.requests.post(path, body).await)
    }
}

impl ContentSource for CurseforgeApi {
    fn site(&self) -> ProjectSource {
        ProjectSource::Curseforge
    }

    /// In the order `ContentQuery::sort_on` names, as through the app. A kind CurseForge has no class for answers nothing.
    async fn search(&self, query: &ContentQuery) -> Result<ContentSearch, ContentError> {
        let page = query.page.clamped();
        let Some(class) = class_of(&query.kind) else {
            return Ok(nothing_found(page));
        };
        if page.offset() >= MOST_RESULTS {
            return Ok(nothing_found(page));
        }
        let mut pairs = vec![
            ("gameId", MINECRAFT.to_string()),
            ("classId", class.to_string()),
            (
                "sortField",
                sort_field(query.sort_on(&ProjectSource::Curseforge)).to_string(),
            ),
            ("sortOrder", "desc".to_owned()),
            ("index", page.offset().to_string()),
            ("pageSize", page_size_within(page).to_string()),
        ];
        if !query.text.is_empty() {
            pairs.push(("searchFilter", query.text.clone()));
        }
        let categories: Vec<u64> = query
            .filters
            .categories
            .iter()
            .filter_map(|id| id_of(id))
            .take(CONTENT_CATEGORIES_MAX)
            .collect();
        if !categories.is_empty() {
            pairs.push((
                "categoryIds",
                serde_json::to_string(&categories).unwrap_or_default(),
            ));
        }
        if let Some(version) = &query.target.minecraft_version {
            pairs.push(("gameVersion", version.clone()));
        }
        if query.kind.has_loader() {
            if let Some(loader) = query.target.loader.as_ref().and_then(loader_type) {
                pairs.push(("modLoaderType", loader.to_string()));
            }
        }
        let Some(answer) = self.get::<Page<RawProject>>("/mods/search", &pairs).await? else {
            return Ok(nothing_found(page));
        };
        let projects: Vec<ProjectHit> = answer
            .data
            .iter()
            .filter_map(|raw| {
                let project = project_of(raw, Some(class))?;
                self.remember(raw.id, Some(project.clone()));
                if project.kind != query.kind {
                    return None;
                }
                Some(ProjectHit {
                    project,
                    downloads: raw.download_count.unwrap_or(0),
                })
            })
            .collect();
        Ok(ContentSearch {
            projects,
            pagination: pagination(
                page.page,
                page.limit,
                answer.pagination.total_count.min(MOST_RESULTS),
            ),
        })
    }

    /// CurseForge narrows a search by one loader and one version, which go as the target.
    async fn search_packs(
        &self,
        query: &ContentQuery,
        fit: &PackFit,
    ) -> Result<ContentSearch, ContentError> {
        match fit.narrowed(query) {
            Some(query) => self.search(&query).await,
            None => Ok(nothing_found(query.page)),
        }
    }

    /// A category right under its kind names the class as its parent: it gets none here.
    async fn categories(&self, kind: &ContentKind) -> Result<Vec<ContentCategory>, ContentError> {
        let Some(class) = class_of(kind) else {
            return Ok(Vec::new());
        };
        let pairs = [
            ("gameId", MINECRAFT.to_string()),
            ("classId", class.to_string()),
        ];
        let Some(answer) = self
            .get::<Data<Vec<RawCategoryEntry>>>("/categories", &pairs)
            .await?
        else {
            return Ok(Vec::new());
        };
        Ok(answer
            .data
            .into_iter()
            .filter(|entry| {
                entry.is_class != Some(true) && entry.class_id.is_none_or(|id| id == class)
            })
            .map(|entry| ContentCategory {
                id: entry.id.to_string(),
                name: entry.name,
                parent_id: entry
                    .parent_category_id
                    .filter(|parent| *parent != class)
                    .map(|parent| parent.to_string()),
            })
            .collect())
    }

    async fn projects(&self, ids: &[&str]) -> Result<Vec<Project>, ContentError> {
        let asked = ids_of(ids);
        if asked.is_empty() {
            return Ok(Vec::new());
        }
        let mut found = self.projects_by_id(&asked).await?;
        Ok(asked.iter().filter_map(|id| found.remove(id)).collect())
    }

    /// The project and its description, two questions. CurseForge names no followers, no license and no Discord.
    async fn project_details(&self, id: &str) -> Result<ProjectDetails, ContentError> {
        let id = id_of(id).ok_or_else(not_found)?;
        let answer: Option<Data<RawProject>> = self.get(&format!("/mods/{id}"), &[]).await?;
        let Some(raw) = answer.map(|answer| answer.data) else {
            self.remember(id, None);
            return Err(not_found());
        };
        let project = project_of(&raw, None);
        self.remember(id, project.clone());
        let project = project.ok_or_else(not_found)?;
        let description: Option<Data<Option<String>>> =
            self.get(&format!("/mods/{id}/description"), &[]).await?;
        let links = raw.links.map(|links| ContentLinks {
            source: links.source_url,
            issues: links.issues_url,
            wiki: links.wiki_url,
        });
        Ok(details_of(ContentProjectDetails {
            project,
            description: description.and_then(|answer| answer.data),
            downloads: raw.download_count,
            categories: raw
                .categories
                .into_iter()
                .flatten()
                .map(|category| category.name)
                .collect(),
            links: links.unwrap_or_default(),
            created_at: raw.date_created,
            updated_at: raw.date_modified,
            gallery: raw
                .screenshots
                .into_iter()
                .flatten()
                .map(|picture| picture.url)
                .collect(),
        }))
    }

    /// The project is asked for first: its page names every file's page, and only a mod is filtered by loader.
    async fn files(
        &self,
        project_id: &str,
        target: &ContentTarget,
        page: ContentPage,
    ) -> Result<ContentFiles, ContentError> {
        let id = id_of(project_id).ok_or_else(not_found)?;
        let project = self.project(id).await?.ok_or_else(not_found)?;
        let page = page.clamped();
        if page.offset() >= MOST_RESULTS {
            return Ok(no_files(page));
        }
        let mut pairs = vec![
            ("index", page.offset().to_string()),
            ("pageSize", page_size_within(page).to_string()),
        ];
        if let Some(version) = &target.minecraft_version {
            pairs.push(("gameVersion", version.clone()));
        }
        if project.kind.has_loader() {
            if let Some(loader) = target.loader.as_ref().and_then(loader_type) {
                pairs.push(("modLoaderType", loader.to_string()));
            }
        }
        let answer: Option<Page<RawFile>> = self.get(&format!("/mods/{id}/files"), &pairs).await?;
        let answer = answer.ok_or_else(not_found)?;
        Ok(ContentFiles {
            files: answer
                .data
                .into_iter()
                .filter_map(|raw| file_of(raw, &project))
                .collect(),
            pagination: pagination(
                page.page,
                page.limit,
                answer.pagination.total_count.min(MOST_RESULTS),
            ),
        })
    }

    async fn file(&self, id: &str) -> Result<ContentFile, ContentError> {
        let id = id_of(id).ok_or_else(not_found)?;
        let answer: Option<Data<Vec<RawFile>>> = self
            .post("/mods/files", &FileIds { file_ids: &[id] })
            .await?;
        let raw = answer
            .and_then(|answer| answer.data.into_iter().find(|raw| raw.id == id))
            .ok_or_else(not_found)?;
        let project = self.project(raw.mod_id).await?.ok_or_else(not_found)?;
        file_of(raw, &project).ok_or_else(not_found)
    }

    /// The files are asked for in batches, then their projects in batches: every file's page needs its project.
    async fn files_by_id(&self, ids: &[&str]) -> Result<Vec<ContentFile>, ContentError> {
        let asked = ids_of(ids);
        let mut raws: Vec<RawFile> = Vec::new();
        for chunk in asked.chunks(BATCH) {
            let answer: Option<Data<Vec<RawFile>>> = self
                .post("/mods/files", &FileIds { file_ids: chunk })
                .await?;
            raws.extend(answer.map(|answer| answer.data).unwrap_or_default());
        }
        let project_ids = distinct(raws.iter().map(|raw| raw.mod_id));
        let projects = self.projects_by_id(&project_ids).await?;
        let mut files: Vec<ContentFile> = raws
            .into_iter()
            .filter_map(|raw| {
                let project = projects.get(&raw.mod_id)?;
                file_of(raw, project)
            })
            .collect();
        let mut ordered = Vec::new();
        for id in asked {
            if let Some(index) = files.iter().position(|file| file.id == id.to_string()) {
                ordered.push(files.swap_remove(index));
            }
        }
        Ok(ordered)
    }

    async fn changelog(
        &self,
        project_id: &str,
        file_id: &str,
    ) -> Result<Option<String>, ContentError> {
        let project_id = id_of(project_id).ok_or_else(not_found)?;
        let file_id = id_of(file_id).ok_or_else(not_found)?;
        self.project(project_id).await?.ok_or_else(not_found)?;
        let answer: Option<Data<Option<String>>> = self
            .get(
                &format!("/mods/{project_id}/files/{file_id}/changelog"),
                &[],
            )
            .await?;
        Ok(non_empty(answer.ok_or_else(not_found)?.data))
    }

    /// From the newest files CurseForge lists next to each project: no request per file.
    async fn newest(
        &self,
        installed: &[InstalledContent],
        target: &ContentTarget,
        level: ReleaseLevel,
    ) -> Result<Vec<NewestFile>, ContentError> {
        let ids: Vec<&str> = installed
            .iter()
            .map(|file| file.project_id.as_str())
            .collect();
        let projects = self.projects(&ids).await?;
        Ok(newest_of(&projects, installed, target, level))
    }

    /// CurseForge answers every fingerprint at once with the file behind each; the projects come in one more request. A match is taken only when the file's SHA-1 is the one CurseForge publishes.
    async fn identify(&self, files: &[HashedFile]) -> Result<Vec<IdentifiedFile>, ContentError> {
        let fingerprints = fingerprints_of(files);
        if fingerprints.is_empty() {
            return Ok(Vec::new());
        }
        let mut matches = Vec::new();
        for chunk in fingerprints.chunks(CONTENT_FINGERPRINTS_MAX) {
            let answer: Option<Data<RawMatches>> = self
                .post(
                    &format!("/fingerprints/{MINECRAFT}"),
                    &Fingerprints {
                        fingerprints: chunk,
                    },
                )
                .await?;
            let found = answer
                .and_then(|answer| answer.data.exact_matches)
                .unwrap_or_default();
            let project_ids = distinct(found.iter().map(|found| found.file.mod_id));
            let projects = self.projects_by_id(&project_ids).await?;
            for found in found {
                let Some(fingerprint) = found.file.file_fingerprint else {
                    continue;
                };
                let Some(project) = projects.get(&found.file.mod_id) else {
                    continue;
                };
                let Some(file) = file_of(found.file, project) else {
                    continue;
                };
                matches.push(FingerprintMatch {
                    fingerprint,
                    project: project.clone(),
                    file,
                });
            }
        }
        Ok(identified_of(files, &matches))
    }
}

#[cfg(test)]
mod tests;
