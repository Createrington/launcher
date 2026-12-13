use launcher_install::{InstallError, Instance, InstanceId, Instances};

use super::Game;

impl Game {
    /// The instance with this ID, refused with `GameRunning` while its game runs, which holds its files open.
    pub async fn instance_if_not_running(
        &self,
        id: &InstanceId,
        instances: &Instances,
    ) -> Result<Instance, InstallError> {
        if self.is_running(id) {
            return Err(InstallError::GameRunning);
        }
        instances.find(id).await
    }

    /// The instance with this ID, refused with `GameRunning` while any game runs: for a change to what instances share.
    pub async fn instance_if_none_running(
        &self,
        id: &InstanceId,
        instances: &Instances,
    ) -> Result<Instance, InstallError> {
        if self.is_any_running() {
            return Err(InstallError::GameRunning);
        }
        instances.find(id).await
    }

    /// The instance with this ID when its content may be added to, updated, switched or deleted now: refused while its game runs and with `ContentUnmanaged` while content management is off for it. Every caller that changes content asks here, whoever it acts for.
    pub async fn instance_if_content_may_change(
        &self,
        id: &InstanceId,
        instances: &Instances,
    ) -> Result<Instance, InstallError> {
        let instance = self.instance_if_not_running(id, instances).await?;
        self.settings.check_content_management(&instance).await?;
        Ok(instance)
    }
}

#[cfg(test)]
mod tests {
    use launcher_core::config::Channel;
    use launcher_install::{InstallError, Instances};
    use launcher_testing::Scratch;

    use crate::testing::{game_in, instance_in};

    #[tokio::test]
    async fn content_changes_only_where_it_is_managed_and_no_game_of_the_instance_runs() {
        let root = Scratch::new("content-may-change");
        let dir = root.path();
        let game = game_in(dir);
        let instances = Instances::new(dir, Channel::Dev);
        let instance = instance_in(dir).await;
        let id = &instance.id;

        let unmanaged = game.instance_if_content_may_change(id, &instances).await;
        assert!(matches!(unmanaged, Err(InstallError::ContentUnmanaged)));

        game.settings.manage_content(&instance).await;
        let free = game.instance_if_content_may_change(id, &instances).await;
        assert_eq!(free.unwrap().id, *id);

        let playing = game.claim(id);
        let running = game.instance_if_content_may_change(id, &instances).await;
        assert!(matches!(running, Err(InstallError::GameRunning)));
        drop(playing);
        let stopped = game.instance_if_content_may_change(id, &instances).await;
        assert!(stopped.is_ok());
    }

    #[tokio::test]
    async fn a_running_game_holds_its_own_instance_and_what_all_of_them_share() {
        let root = Scratch::new("instance-if-running");
        let dir = root.path();
        let game = game_in(dir);
        let instances = Instances::new(dir, Channel::Dev);
        let instance = instance_in(dir).await;
        let other = "another-instance".parse().unwrap();

        let _playing = game.claim(&other);
        assert!(game
            .instance_if_not_running(&instance.id, &instances)
            .await
            .is_ok());
        let shared = game.instance_if_none_running(&instance.id, &instances);
        assert!(matches!(shared.await, Err(InstallError::GameRunning)));
        let own = game.instance_if_not_running(&other, &instances).await;
        assert!(matches!(own, Err(InstallError::GameRunning)));
    }
}
