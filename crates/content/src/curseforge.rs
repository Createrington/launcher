use std::{collections::HashMap, future::Future, sync::Arc};

use launcher_api::{
    ApiError, AppContent, ContentCategory, ContentFile, ContentFiles, ContentKind, ContentLoader,
    ContentPage, ContentQuery, ContentSearch, ContentTarget, ErrorCode, Project, ProjectSource,
    ReleaseLevel,
};

use crate::{
    api::CurseforgeApi,
    error::ContentError,
    key::CurseforgeKey,
    offered::CURSEFORGE_MOST_RESULTS,
    shared::{
        curseforge::{
            details_of, fingerprints_of, id_of, identified_of, ids_of, newest_of, not_found,
        },
        no_files, non_empty, nothing_found,
    },
    source::{
        ContentSource, HashedFile, IdentifiedFile, InstalledContent, NewestFile, PackFit,
        ProjectDetails,
    },
};

/// Whether the app answers `page`: it refuses one that reaches past the results CurseForge lists.
fn is_listed(page: ContentPage) -> bool {
    page.offset() + u64::from(page.limit) <= u64::from(CURSEFORGE_MOST_RESULTS)
}

/// CurseForge, asked through the main app as the signed-in player, because no CurseForge key ships in the launcher. With the player's own key set, CurseForge is asked directly first, and through the app while it does not answer with the key, and again for good once it refuses that key.
pub struct Curseforge<A> {
    app: A,
    key: Option<Arc<CurseforgeKey>>,
}

impl<A: AppContent> Curseforge<A> {
    pub fn new(app: A) -> Self {
        Self { app, key: None }
    }

    /// Asks CurseForge directly with the key while one is set and accepted, else through the app.
    pub fn with_key(app: A, key: Arc<CurseforgeKey>) -> Self {
        Self {
            app,
            key: Some(key),
        }
    }

    async fn first<T, Fut>(
        &self,
        direct: impl FnOnce(Arc<CurseforgeApi>) -> Fut,
        through_app: impl Future<Output = Result<T, ContentError>>,
    ) -> Result<T, ContentError>
    where
        Fut: Future<Output = Result<T, ContentError>>,
    {
        let Some(key) = &self.key else {
            return through_app.await;
        };
        let Some(site) = key.site().await else {
            return through_app.await;
        };
        let unanswered = match direct(Arc::clone(&site)).await {
            Err(error @ ContentError::KeyRefused { .. }) => {
                if matches!(site.check().await, Err(ContentError::KeyRefused { .. })) {
                    log::warn!(
                        "CurseForge refused the player's key, asking through the app from now on"
                    );
                    key.note_refused(&site);
                    None
                } else {
                    log::warn!(
                        "CurseForge refused one question without refusing the key, asking the app this once"
                    );
                    Some(error)
                }
            }
            Err(
                error @ (ContentError::Unavailable { .. }
                | ContentError::Network { .. }
                | ContentError::Unreachable { .. }),
            ) => {
                log::warn!("{error}, asking the app this once");
                Some(error)
            }
            answer => return answer,
        };
        match (through_app.await, unanswered) {
            (Err(ContentError::NoAccess { .. } | ContentError::Session { .. }), Some(error)) => {
                Err(error)
            }
            (answer, _) => answer,
        }
    }

    async fn app_search(&self, query: &ContentQuery) -> Result<ContentSearch, ContentError> {
        let page = query.page.clamped();
        if !is_listed(page) {
            return Ok(nothing_found(page));
        }
        let query = ContentQuery {
            page,
            ..query.clone()
        };
        self.app.search_content(&query).await.map_err(app_error)
    }

    async fn app_categories(
        &self,
        kind: &ContentKind,
    ) -> Result<Vec<ContentCategory>, ContentError> {
        self.app.content_categories(kind).await.map_err(app_error)
    }

    async fn app_projects(&self, ids: &[&str]) -> Result<Vec<Project>, ContentError> {
        let asked = ids_of(ids);
        if asked.is_empty() {
            return Ok(Vec::new());
        }
        let found = self.app.content_projects(&asked).await.map_err(app_error)?;
        let mut by_id: HashMap<String, Project> = found
            .projects
            .into_iter()
            .map(|project| (project.id.clone(), project))
            .collect();
        Ok(asked
            .iter()
            .filter_map(|id| by_id.remove(&id.to_string()))
            .collect())
    }

    async fn app_project_details(&self, id: &str) -> Result<ProjectDetails, ContentError> {
        let id = id_of(id).ok_or_else(not_found)?;
        let found = self.app.content_project(id).await.map_err(app_error)?;
        Ok(details_of(found))
    }

    async fn app_files(
        &self,
        project_id: &str,
        target: &ContentTarget,
        page: ContentPage,
    ) -> Result<ContentFiles, ContentError> {
        let id = id_of(project_id).ok_or_else(not_found)?;
        let page = page.clamped();
        if !is_listed(page) {
            return Ok(no_files(page));
        }
        self.app
            .content_files(id, target, page)
            .await
            .map_err(app_error)
    }

    async fn app_file(&self, id: &str) -> Result<ContentFile, ContentError> {
        let id = id_of(id).ok_or_else(not_found)?;
        self.app.content_file(id).await.map_err(app_error)
    }

    async fn app_files_by_id(&self, ids: &[&str]) -> Result<Vec<ContentFile>, ContentError> {
        let asked = ids_of(ids);
        if asked.is_empty() {
            return Ok(Vec::new());
        }
        let found = self
            .app
            .content_files_by_id(&asked)
            .await
            .map_err(app_error)?;
        let mut by_id: HashMap<String, ContentFile> = found
            .files
            .into_iter()
            .map(|file| (file.id.clone(), file))
            .collect();
        Ok(asked
            .iter()
            .filter_map(|id| by_id.remove(&id.to_string()))
            .collect())
    }

    async fn app_few_files_by_id(&self, ids: &[&str]) -> Result<Vec<ContentFile>, ContentError> {
        let asked = ids_of(ids);
        let [first, second, third, fourth] = match asked.as_slice() {
            [] => return Ok(Vec::new()),
            [a] => [Some(*a), None, None, None],
            [a, b] => [Some(*a), Some(*b), None, None],
            [a, b, c] => [Some(*a), Some(*b), Some(*c), None],
            [a, b, c, d] => [Some(*a), Some(*b), Some(*c), Some(*d)],
            _ => return self.app_files_by_id(ids).await,
        };
        let ask = |id: Option<u64>| {
            // Boxed because `join!` holds its arms inline: four requests made the future of a content install too large for the 1 MB stack of the main thread on Windows, which ends the launcher without a word.
            Box::pin(async move {
                match id {
                    Some(id) => Some(self.app.content_file(id).await.map_err(app_error)),
                    None => None,
                }
            })
        };
        let answers = tokio::join!(ask(first), ask(second), ask(third), ask(fourth));
        let mut files = Vec::new();
        for answer in [answers.0, answers.1, answers.2, answers.3]
            .into_iter()
            .flatten()
        {
            match answer {
                Ok(file) => files.push(file),
                Err(ContentError::NotFound { .. }) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(files)
    }

    async fn app_search_packs(
        &self,
        query: &ContentQuery,
        fit: &PackFit,
    ) -> Result<ContentSearch, ContentError> {
        match fit.narrowed(query) {
            Some(query) => self.app_search(&query).await,
            None => Ok(nothing_found(query.page)),
        }
    }

    async fn app_changelog(
        &self,
        project_id: &str,
        file_id: &str,
    ) -> Result<Option<String>, ContentError> {
        let project_id = id_of(project_id).ok_or_else(not_found)?;
        let file_id = id_of(file_id).ok_or_else(not_found)?;
        let changelog = self
            .app
            .content_changelog(project_id, file_id)
            .await
            .map_err(app_error)?;
        Ok(non_empty(changelog))
    }

    async fn app_newest(
        &self,
        installed: &[InstalledContent],
        target: &ContentTarget,
        level: ReleaseLevel,
    ) -> Result<Vec<NewestFile>, ContentError> {
        let ids: Vec<&str> = installed
            .iter()
            .map(|file| file.project_id.as_str())
            .collect();
        let projects = self.app_projects(&ids).await?;
        Ok(newest_of(&projects, installed, target, level))
    }

    async fn app_identify(
        &self,
        files: &[HashedFile],
    ) -> Result<Vec<IdentifiedFile>, ContentError> {
        let fingerprints = fingerprints_of(files);
        if fingerprints.is_empty() {
            return Ok(Vec::new());
        }
        let found = self
            .app
            .identify_fingerprints(&fingerprints)
            .await
            .map_err(app_error)?;
        Ok(identified_of(files, &found.matches))
    }
}

fn searched(query: &ContentQuery) -> ContentQuery {
    let mut query = query.clone();
    if query.kind == ContentKind::Mod && query.target.loader == Some(ContentLoader::Quilt) {
        query.target.loader = Some(ContentLoader::Fabric);
    }
    query
}

fn next_loaded(target: &ContentTarget) -> Option<ContentTarget> {
    let next = target.loader.as_ref()?.loads().into_iter().nth(1)?;
    Some(ContentTarget {
        loader: Some(next),
        ..target.clone()
    })
}

fn app_error(error: ApiError) -> ContentError {
    let site = ProjectSource::Curseforge;
    match error {
        ApiError::Network(source) => ContentError::Network { site, source },
        ApiError::Response(source) => ContentError::Response { site, source },
        ApiError::Refused {
            status,
            code,
            message,
            ..
        } => match code {
            Some(ErrorCode::ProjectNotFound | ErrorCode::FileNotFound) => {
                ContentError::NotFound { site }
            }
            Some(ErrorCode::NotAMember | ErrorCode::Banned) => ContentError::NoAccess { site },
            Some(ErrorCode::ContentUnavailable) => ContentError::Unavailable { site, status },
            _ if status == 404 => ContentError::NotFound { site },
            _ if status == 429 || status >= 500 => ContentError::Unavailable { site, status },
            _ => ContentError::Refused {
                site,
                status,
                message,
            },
        },
        ApiError::UpdateRequired => ContentError::UpdateRequired { site },
        source @ (ApiError::NoSession | ApiError::SignedOut { .. }) => {
            ContentError::Session { site, source }
        }
    }
}

impl<A: AppContent> ContentSource for Curseforge<A> {
    fn site(&self) -> ProjectSource {
        ProjectSource::Curseforge
    }

    async fn search(&self, query: &ContentQuery) -> Result<ContentSearch, ContentError> {
        let query = &searched(query);
        self.first(
            |site| async move { site.search(query).await },
            self.app_search(query),
        )
        .await
    }

    async fn search_packs(
        &self,
        query: &ContentQuery,
        fit: &PackFit,
    ) -> Result<ContentSearch, ContentError> {
        self.first(
            |site| async move { site.search_packs(query, fit).await },
            self.app_search_packs(query, fit),
        )
        .await
    }

    async fn categories(&self, kind: &ContentKind) -> Result<Vec<ContentCategory>, ContentError> {
        self.first(
            |site| async move { site.categories(kind).await },
            self.app_categories(kind),
        )
        .await
    }

    async fn projects(&self, ids: &[&str]) -> Result<Vec<Project>, ContentError> {
        self.first(
            |site| async move { site.projects(ids).await },
            self.app_projects(ids),
        )
        .await
    }

    async fn project_details(&self, id: &str) -> Result<ProjectDetails, ContentError> {
        self.first(
            |site| async move { site.project_details(id).await },
            self.app_project_details(id),
        )
        .await
    }

    async fn files(
        &self,
        project_id: &str,
        target: &ContentTarget,
        page: ContentPage,
    ) -> Result<ContentFiles, ContentError> {
        let listed = self
            .first(
                |site| async move { site.files(project_id, target, page).await },
                self.app_files(project_id, target, page),
            )
            .await?;
        let Some(next) = next_loaded(target).filter(|_| listed.pagination.total == 0) else {
            return Ok(listed);
        };
        let next = &next;
        self.first(
            |site| async move { site.files(project_id, next, page).await },
            self.app_files(project_id, next, page),
        )
        .await
    }

    async fn file(&self, id: &str) -> Result<ContentFile, ContentError> {
        self.first(|site| async move { site.file(id).await }, self.app_file(id))
            .await
    }

    async fn files_by_id(&self, ids: &[&str]) -> Result<Vec<ContentFile>, ContentError> {
        self.first(
            |site| async move { site.files_by_id(ids).await },
            self.app_files_by_id(ids),
        )
        .await
    }

    /// CurseForge itself answers a batch like any question, so only the way through the app asks one file at a time.
    async fn few_files_by_id(&self, ids: &[&str]) -> Result<Vec<ContentFile>, ContentError> {
        self.first(
            |site| async move { site.files_by_id(ids).await },
            self.app_few_files_by_id(ids),
        )
        .await
    }

    async fn changelog(
        &self,
        project_id: &str,
        file_id: &str,
    ) -> Result<Option<String>, ContentError> {
        self.first(
            |site| async move { site.changelog(project_id, file_id).await },
            self.app_changelog(project_id, file_id),
        )
        .await
    }

    async fn newest(
        &self,
        installed: &[InstalledContent],
        target: &ContentTarget,
        level: ReleaseLevel,
    ) -> Result<Vec<NewestFile>, ContentError> {
        self.first(
            |site| async move { site.newest(installed, target, level).await },
            self.app_newest(installed, target, level),
        )
        .await
    }

    async fn identify(&self, files: &[HashedFile]) -> Result<Vec<IdentifiedFile>, ContentError> {
        self.first(
            |site| async move { site.identify(files).await },
            self.app_identify(files),
        )
        .await
    }
}

#[cfg(test)]
mod tests;
