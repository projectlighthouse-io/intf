use domain::{
    ids::{TeamId, UserId},
    store::{StoreResult, TeamStore},
    types::Cidr,
};
use laravel::db;

use crate::{
    SqliteStore,
    models::{
        self, corrupt,
        teams::{TeamRow, TeamUserRow},
    },
};

impl TeamStore for SqliteStore {
    async fn mesh_range(&self, team: TeamId) -> StoreResult<Cidr> {
        self.in_app(async move {
            let row = TeamRow::query().filter(TeamRow::id.eq(team.0)).first_or_fail().await.map_err(models::db)?;
            row.mesh_range.parse().map_err(corrupt("mesh_range"))
        })
        .await
    }

    async fn current_team(&self, user: UserId) -> StoreResult<Option<TeamId>> {
        self.in_app(async move {
            let row = TeamUserRow::query().filter(TeamUserRow::id.eq(user.0)).first().await.map_err(models::db)?;
            Ok(row.and_then(|u| u.current_team_id).map(TeamId))
        })
        .await
    }

    async fn display_name(&self, user: UserId) -> StoreResult<Option<String>> {
        self.in_app(async move {
            let row = TeamUserRow::query().filter(TeamUserRow::id.eq(user.0)).first().await.map_err(models::db)?;
            // `COALESCE(name, email)`: an empty name is still the name.
            Ok(row.map(|u| u.name.unwrap_or(u.email)))
        })
        .await
    }

    async fn ping(&self) -> StoreResult<()> {
        self.in_app(async move { db::query!("SELECT 1").select().await.map(drop).map_err(models::db) }).await
    }
}
