use domain::{
    ids::{TeamId, UserId},
    store::{StoreResult, TeamStore},
    types::Cidr,
};

use crate::{SqliteStore, db};

impl TeamStore for SqliteStore {
    async fn mesh_range(&self, team: TeamId) -> StoreResult<Cidr> {
        run!(&self.pool, |p| {
            sqlx::query_scalar("SELECT mesh_range FROM teams WHERE id = $1").bind(team).fetch_one(p).await.map_err(db)
        })
    }

    async fn current_team(&self, user: UserId) -> StoreResult<Option<TeamId>> {
        run!(&self.pool, |p| {
            let team: Option<Option<TeamId>> = sqlx::query_scalar("SELECT current_team_id FROM users WHERE id = $1")
                .bind(user)
                .fetch_optional(p)
                .await
                .map_err(db)?;
            Ok(team.flatten())
        })
    }

    async fn display_name(&self, user: UserId) -> StoreResult<Option<String>> {
        run!(&self.pool, |p| {
            let name: Option<Option<String>> =
                sqlx::query_scalar("SELECT COALESCE(name, email) FROM users WHERE id = $1")
                    .bind(user)
                    .fetch_optional(p)
                    .await
                    .map_err(db)?;
            Ok(name.flatten())
        })
    }

    async fn ping(&self) -> StoreResult<()> {
        run!(&self.pool, |p| { sqlx::query("SELECT 1").execute(p).await.map(drop).map_err(db) })
    }
}
