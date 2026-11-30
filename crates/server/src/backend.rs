//! The toolkit's stores (sessions, two-factor, passkeys, teams) on whichever database
//! `DATABASE_URL` picked. Each wrapper holds the toolkit's SQLite or Postgres store and
//! forwards every call, so the rest of the app has one type per store and never asks
//! which database it runs on.

#![allow(missing_docs)] // each method forwards to the toolkit trait it implements

use db::Uuid;
use store::Pool;

use crate::access::{OrgRole, TeamRole};

/// `match` on the wrapper and forward the call to whichever store it holds.
macro_rules! forward {
    ($self:ident.$method:ident($($arg:expr),*)) => {
        match $self {
            Self::Sqlite(s) => s.$method($($arg),*).await,
            Self::Postgres(s) => s.$method($($arg),*).await,
        }
    };
}

/// Browser sessions.
#[derive(Clone)]
pub enum Sessions {
    Sqlite(session::SqliteStore),
    Postgres(session::PostgresStore),
}

impl Sessions {
    /// On `pool`'s database.
    pub fn new(pool: &Pool) -> Self {
        match pool {
            Pool::Sqlite(p) => Self::Sqlite(session::SqliteStore::new(p.clone())),
            Pool::Postgres(p) => Self::Postgres(session::PostgresStore::new(p.clone())),
        }
    }
}

impl session::Store for Sessions {
    async fn load(&self, id: &session::SessionId) -> Result<Option<session::Record>, session::Error> {
        forward!(self.load(id))
    }

    async fn save(&self, record: &session::Record) -> Result<(), session::Error> {
        forward!(self.save(record))
    }

    async fn delete(&self, id: &session::SessionId) -> Result<(), session::Error> {
        forward!(self.delete(id))
    }
}

impl session::Devices for Sessions {
    async fn devices(&self, user: i64) -> Result<Vec<session::Device>, session::Error> {
        forward!(self.devices(user))
    }

    async fn revoke(&self, user: i64, device: uuid::Uuid) -> Result<bool, session::Error> {
        forward!(self.revoke(user, device))
    }

    async fn revoke_others(&self, user: i64, keep: uuid::Uuid) -> Result<u64, session::Error> {
        forward!(self.revoke_others(user, keep))
    }
}

impl session::Prune for Sessions {
    async fn prune(&self) -> Result<u64, session::Error> {
        forward!(self.prune())
    }
}

/// Two-factor secrets, backup codes and trusted browsers.
pub enum TwoFactorStore {
    Sqlite(factor2::SqliteStore),
    Postgres(factor2::PostgresStore),
}

impl TwoFactorStore {
    /// On `pool`'s database.
    pub fn new(pool: &Pool) -> Self {
        match pool {
            Pool::Sqlite(p) => Self::Sqlite(factor2::SqliteStore::new(p.clone())),
            Pool::Postgres(p) => Self::Postgres(factor2::PostgresStore::new(p.clone())),
        }
    }
}

impl factor2::Store for TwoFactorStore {
    async fn secret(&self, user: i64) -> Result<Option<factor2::StoredSecret>, factor2::Error> {
        forward!(self.secret(user))
    }

    async fn put_secret(&self, user: i64, sealed: &[u8], now: i64) -> Result<(), factor2::Error> {
        forward!(self.put_secret(user, sealed, now))
    }

    async fn confirm_secret(&self, user: i64, now: i64, step: i64) -> Result<bool, factor2::Error> {
        forward!(self.confirm_secret(user, now, step))
    }

    async fn use_step(&self, user: i64, step: i64) -> Result<bool, factor2::Error> {
        forward!(self.use_step(user, step))
    }

    async fn delete_secret(&self, user: i64) -> Result<(), factor2::Error> {
        forward!(self.delete_secret(user))
    }

    async fn replace_backup_codes(&self, user: i64, hashes: &[Vec<u8>]) -> Result<(), factor2::Error> {
        forward!(self.replace_backup_codes(user, hashes))
    }

    async fn use_backup_code(&self, user: i64, hash: &[u8], now: i64) -> Result<bool, factor2::Error> {
        forward!(self.use_backup_code(user, hash, now))
    }

    async fn unused_backup_codes(&self, user: i64) -> Result<usize, factor2::Error> {
        forward!(self.unused_backup_codes(user))
    }

    async fn add_device(&self, device: factor2::NewDevice) -> Result<(), factor2::Error> {
        forward!(self.add_device(device))
    }

    async fn device_by_token(&self, token_hash: &[u8]) -> Result<Option<factor2::TrustedDevice>, factor2::Error> {
        forward!(self.device_by_token(token_hash))
    }

    async fn touch_device(&self, id: i64, now: i64) -> Result<(), factor2::Error> {
        forward!(self.touch_device(id, now))
    }

    async fn devices(&self, user: i64) -> Result<Vec<factor2::TrustedDevice>, factor2::Error> {
        forward!(self.devices(user))
    }

    async fn delete_device(&self, user: i64, uuid: Uuid<factor2::TrustedDevice>) -> Result<bool, factor2::Error> {
        forward!(self.delete_device(user, uuid))
    }

    async fn delete_all(&self, user: i64) -> Result<(), factor2::Error> {
        forward!(self.delete_all(user))
    }
}

/// Passkeys.
pub enum PasskeyStore {
    Sqlite(passkeys::SqliteStore),
    Postgres(passkeys::PostgresStore),
}

impl PasskeyStore {
    /// On `pool`'s database.
    pub fn new(pool: &Pool) -> Self {
        match pool {
            Pool::Sqlite(p) => Self::Sqlite(passkeys::SqliteStore::new(p.clone())),
            Pool::Postgres(p) => Self::Postgres(passkeys::PostgresStore::new(p.clone())),
        }
    }
}

impl passkeys::Store for PasskeyStore {
    async fn add(&self, passkey: passkeys::NewPasskey) -> Result<(), passkeys::Error> {
        forward!(self.add(passkey))
    }

    async fn passkeys(&self, user: i64) -> Result<Vec<passkeys::Passkey>, passkeys::Error> {
        forward!(self.passkeys(user))
    }

    async fn by_credential_id(&self, credential_id: &[u8]) -> Result<Option<passkeys::Passkey>, passkeys::Error> {
        forward!(self.by_credential_id(credential_id))
    }

    async fn used(&self, id: i64, credential: &passkeys::Credential, now: i64) -> Result<(), passkeys::Error> {
        forward!(self.used(id, credential, now))
    }

    async fn rename(&self, user: i64, passkey: Uuid<passkeys::Passkey>, name: &str) -> Result<bool, passkeys::Error> {
        forward!(self.rename(user, passkey, name))
    }

    async fn delete(&self, user: i64, passkey: Uuid<passkeys::Passkey>) -> Result<bool, passkeys::Error> {
        forward!(self.delete(user, passkey))
    }

    async fn delete_all(&self, user: i64) -> Result<(), passkeys::Error> {
        forward!(self.delete_all(user))
    }
}

/// Teams, organizations and invitations, with intf's roles.
#[derive(Clone)]
pub enum TeamStore {
    Sqlite(teams::SqliteStore<TeamRole, OrgRole>),
    Postgres(teams::PostgresStore<TeamRole, OrgRole>),
}

impl TeamStore {
    /// On `pool`'s database.
    pub fn new(pool: &Pool) -> Self {
        match pool {
            Pool::Sqlite(p) => Self::Sqlite(teams::SqliteStore::new(p.clone())),
            Pool::Postgres(p) => Self::Postgres(teams::PostgresStore::new(p.clone())),
        }
    }
}

type Invitation = teams::InvitationOf<TeamStore>;
type Target = teams::Target<TeamRole, OrgRole>;

impl teams::Store for TeamStore {
    type Role = TeamRole;
    type OrgRole = OrgRole;

    async fn create_org(&self, owner: i64, name: &str) -> Result<teams::Org, teams::Error> {
        forward!(self.create_org(owner, name))
    }

    async fn org(&self, id: i64) -> Result<Option<teams::Org>, teams::Error> {
        forward!(self.org(id))
    }

    async fn org_by_uuid(&self, id: Uuid<teams::Org>) -> Result<Option<teams::Org>, teams::Error> {
        forward!(self.org_by_uuid(id))
    }

    async fn rename_org(&self, id: i64, name: &str) -> Result<(), teams::Error> {
        forward!(self.rename_org(id, name))
    }

    async fn delete_org(&self, id: i64) -> Result<(), teams::Error> {
        forward!(self.delete_org(id))
    }

    async fn org_role(&self, org: i64, user: i64) -> Result<Option<OrgRole>, teams::Error> {
        forward!(self.org_role(org, user))
    }

    async fn set_org_role(&self, org: i64, user: i64, role: OrgRole) -> Result<(), teams::Error> {
        forward!(self.set_org_role(org, user, role))
    }

    async fn remove_org_member(&self, org: i64, user: i64) -> Result<(), teams::Error> {
        forward!(self.remove_org_member(org, user))
    }

    async fn org_members(&self, org: i64) -> Result<Vec<teams::Member<OrgRole>>, teams::Error> {
        forward!(self.org_members(org))
    }

    async fn orgs_of(&self, user: i64) -> Result<Vec<(teams::Org, OrgRole)>, teams::Error> {
        forward!(self.orgs_of(user))
    }

    async fn create_team(&self, owner: i64, org: Option<i64>, name: &str) -> Result<teams::Team, teams::Error> {
        forward!(self.create_team(owner, org, name))
    }

    async fn team(&self, id: i64) -> Result<Option<teams::Team>, teams::Error> {
        forward!(self.team(id))
    }

    async fn team_by_uuid(&self, id: Uuid<teams::Team>) -> Result<Option<teams::Team>, teams::Error> {
        forward!(self.team_by_uuid(id))
    }

    async fn rename_team(&self, id: i64, name: &str) -> Result<(), teams::Error> {
        forward!(self.rename_team(id, name))
    }

    async fn delete_team(&self, id: i64) -> Result<(), teams::Error> {
        forward!(self.delete_team(id))
    }

    async fn team_role(&self, team: i64, user: i64) -> Result<Option<TeamRole>, teams::Error> {
        forward!(self.team_role(team, user))
    }

    async fn set_team_role(&self, team: i64, user: i64, role: TeamRole) -> Result<(), teams::Error> {
        forward!(self.set_team_role(team, user, role))
    }

    async fn remove_team_member(&self, team: i64, user: i64) -> Result<(), teams::Error> {
        forward!(self.remove_team_member(team, user))
    }

    async fn team_members(&self, team: i64) -> Result<Vec<teams::Member<TeamRole>>, teams::Error> {
        forward!(self.team_members(team))
    }

    async fn teams_of(&self, user: i64) -> Result<Vec<(teams::Team, TeamRole)>, teams::Error> {
        forward!(self.teams_of(user))
    }

    async fn org_teams(&self, org: i64) -> Result<Vec<teams::Team>, teams::Error> {
        forward!(self.org_teams(org))
    }

    async fn create_invitation(
        &self,
        email: &str,
        target: Target,
        invited_by: i64,
        expires_at: i64,
        token_hash: &str,
    ) -> Result<Invitation, teams::Error> {
        forward!(self.create_invitation(email, target, invited_by, expires_at, token_hash))
    }

    async fn invitation(&self, token_hash: &str) -> Result<Option<Invitation>, teams::Error> {
        forward!(self.invitation(token_hash))
    }

    async fn team_invitations(&self, team: i64) -> Result<Vec<Invitation>, teams::Error> {
        forward!(self.team_invitations(team))
    }

    async fn org_invitations(&self, org: i64) -> Result<Vec<Invitation>, teams::Error> {
        forward!(self.org_invitations(org))
    }

    async fn delete_invitation(&self, id: i64) -> Result<(), teams::Error> {
        forward!(self.delete_invitation(id))
    }

    async fn current_team_id(&self, user: i64) -> Result<Option<i64>, teams::Error> {
        forward!(self.current_team_id(user))
    }

    async fn set_current_team_id(&self, user: i64, team: Option<i64>) -> Result<(), teams::Error> {
        forward!(self.set_current_team_id(user, team))
    }
}
