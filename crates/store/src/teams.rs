use domain::{
    ids::TeamId,
    store::{StoreResult, TeamStore},
    types::Cidr,
};

use crate::{SqliteStore, db};

impl TeamStore for SqliteStore {
    async fn mesh_range(&self, team: TeamId) -> StoreResult<Cidr> {
        sqlx::query_scalar("SELECT mesh_range FROM teams WHERE id = ?")
            .bind(team)
            .fetch_one(&self.pool)
            .await
            .map_err(db)
    }
}
