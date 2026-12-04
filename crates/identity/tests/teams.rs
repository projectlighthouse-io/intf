//! Teams on the real migrations: SQLite in memory always, and Postgres too when
//! `TEST_DATABASE_URL=postgres://…` is set (a fresh database per test). Ported from the
//! toolkit `teams` crate's tests (stores, current team, guard), for the parts intf uses, plus
//! compatibility with rows the toolkit crate writes and reads.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::str::FromStr;

use identity::{
    MemorySession, SessionData,
    teams::{self, Guard, Member, Role, Visit},
};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use store::{Pool, run};
use uuid::Uuid;

/// The last migration the toolkit's tables match: the next one (`20261203000001`) stores uuids
/// as text and `created_at` as Laravel timestamps, which the toolkit can't read or write.
const TOOLKIT_SCHEMA: i64 = 20261130000030;

async fn sqlite_pool() -> sqlx::SqlitePool {
    let pool = sqlite_pool_at(None).await;
    sqlx::migrate!("../../migrations").run(&pool).await.unwrap();
    pool
}

/// SQLite in memory, migrated up to `version` (or not at all).
async fn sqlite_pool_at(version: Option<i64>) -> sqlx::SqlitePool {
    let opts = SqliteConnectOptions::from_str("sqlite::memory:").unwrap().foreign_keys(true);
    // One connection: each in-memory connection is its own database.
    let pool = SqlitePoolOptions::new().max_connections(1).connect_with(opts).await.unwrap();
    if let Some(version) = version {
        sqlx::migrate!("../../migrations").run_to(version, &pool).await.unwrap();
    }
    pool
}

async fn postgres() -> Option<Pool> {
    let url = std::env::var("TEST_DATABASE_URL").ok().filter(|u| u.starts_with("postgres"))?;
    let admin = sqlx::PgPool::connect(&url).await.expect("admin connect");
    let name = format!("intf_t_{}", Uuid::now_v7().simple());
    sqlx::query(sqlx::AssertSqlSafe(&*format!("CREATE DATABASE {name}"))).execute(&admin).await.unwrap();
    admin.close().await;
    let base = url.rsplit_once('/').map_or(url.as_str(), |(b, _)| b);
    let pool = sqlx::PgPool::connect(&format!("{base}/{name}")).await.unwrap();
    sqlx::migrate!("../../migrations-pg").run(&pool).await.unwrap();
    Some(Pool::Postgres(pool))
}

/// Every database to run a test on.
async fn databases() -> Vec<Pool> {
    let mut out = vec![Pool::Sqlite(sqlite_pool().await)];
    out.extend(postgres().await);
    out
}

async fn user(pool: &Pool, email: &str) -> i64 {
    run!(pool, |p| {
        sqlx::query_scalar("INSERT INTO users (uuid, email) VALUES ($1, $2) RETURNING id")
            .bind(domain::ids::UserUuid::new())
            .bind(email)
            .fetch_one(p)
            .await
    })
    .unwrap()
}

/// A user as the toolkit stored one (a 16-byte BLOB uuid), before `20261203000001`.
async fn toolkit_user(pool: &sqlx::SqlitePool, email: &str) -> i64 {
    sqlx::query_scalar("INSERT INTO users (uuid, email) VALUES ($1, $2) RETURNING id")
        .bind(Uuid::now_v7())
        .bind(email)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// What the toolkit's `add_member` did; intf has no such action yet.
async fn add_member(pool: &Pool, team: i64, user: i64, role: &str) {
    run!(pool, |p| {
        sqlx::query("INSERT INTO team_members (team_id, user_id, role) VALUES ($1, $2, $3)")
            .bind(team)
            .bind(user)
            .bind(role)
            .execute(p)
            .await
            .map(drop)
    })
    .unwrap();
}

async fn remove_member(pool: &Pool, team: i64, user: i64) {
    run!(pool, |p| {
        sqlx::query("DELETE FROM team_members WHERE team_id = $1 AND user_id = $2")
            .bind(team)
            .bind(user)
            .execute(p)
            .await
            .map(drop)
    })
    .unwrap();
}

async fn delete_team(pool: &Pool, team: i64) {
    for sql in ["DELETE FROM team_members WHERE team_id = $1", "DELETE FROM teams WHERE id = $1"] {
        run!(pool, |p| sqlx::query(sql).bind(team).execute(p).await.map(drop)).unwrap();
    }
}

fn name(m: Option<teams::Membership>) -> String {
    m.map_or("none".into(), |m| m.team.name)
}

#[tokio::test]
async fn stores_round_trip() {
    for pool in databases().await {
        let (ada, bob, cy) =
            (user(&pool, "ada@x.com").await, user(&pool, "bob@x.com").await, user(&pool, "cy@x.com").await);
        let core = teams::create_team(&pool, ada, "Core").await.unwrap();
        assert_eq!(teams::role(&pool, core.id, ada).await.unwrap(), Some(Role::Owner), "the creator owns it");
        assert_eq!(teams::team_by_uuid(&pool, core.uuid).await.unwrap().as_ref(), Some(&core), "uuid round-trips");
        assert!(teams::team_by_uuid(&pool, Uuid::now_v7()).await.unwrap().is_none());
        assert_eq!(core.uuid.get_version_num(), 7);

        let side = teams::create_team(&pool, cy, "Core").await.unwrap();
        let side2 = teams::create_team(&pool, cy, "Core").await.unwrap();
        assert_ne!(side.id, side2.id, "standalone teams share names");
        assert_ne!(side.uuid, side2.uuid);

        let org: Option<Option<i64>> = run!(&pool, |p| {
            sqlx::query_scalar("SELECT organization_id FROM teams WHERE id = $1").bind(core.id).fetch_optional(p).await
        })
        .unwrap();
        assert_eq!(org, Some(None), "standalone");
        let range: String = run!(&pool, |p| {
            sqlx::query_scalar("SELECT mesh_range FROM teams WHERE id = $1").bind(core.id).fetch_one(p).await
        })
        .unwrap();
        assert_eq!(range, "10.80.0.0/16", "intf's column keeps its default");

        add_member(&pool, core.id, bob, "admin").await;
        add_member(&pool, side.id, bob, "member").await;
        assert_eq!(teams::role(&pool, core.id, bob).await.unwrap(), Some(Role::Admin));
        assert_eq!(teams::role(&pool, side2.id, bob).await.unwrap(), None);
        assert_eq!(
            teams::team_members(&pool, core.id).await.unwrap(),
            [Member { user_id: ada, role: Role::Owner }, Member { user_id: bob, role: Role::Admin }],
            "by user id"
        );
        let of = teams::teams_of(&pool, bob).await.unwrap();
        assert_eq!(
            of.iter().map(|m| (m.team.id, m.role)).collect::<Vec<_>>(),
            [(core.id, Role::Admin), (side.id, Role::Member)]
        );
        assert!(teams::teams_of(&pool, user(&pool, "dee@x.com").await).await.unwrap().is_empty());
        assert_eq!(teams::membership_by_uuid(&pool, side.uuid, bob).await.unwrap().map(|m| m.role), Some(Role::Member));
        assert_eq!(teams::membership_by_uuid(&pool, side2.uuid, bob).await.unwrap(), None);

        // A role intf doesn't define grants nothing.
        add_member(&pool, side2.id, ada, "billing").await;
        assert_eq!(teams::role(&pool, side2.id, ada).await.unwrap(), None);
        assert_eq!(teams::membership(&pool, side2.id, ada).await.unwrap(), None);
        assert_eq!(teams::teams_of(&pool, ada).await.unwrap().len(), 1);
        assert_eq!(teams::team_members(&pool, side2.id).await.unwrap(), [Member { user_id: cy, role: Role::Owner }]);

        assert_eq!(teams::current_team_id(&pool, ada).await.unwrap(), None);
        teams::set_current_team_id(&pool, ada, Some(core.id)).await.unwrap();
        assert_eq!(teams::current_team_id(&pool, ada).await.unwrap(), Some(core.id));
        teams::set_current_team_id(&pool, ada, None).await.unwrap();
        assert_eq!(teams::current_team_id(&pool, ada).await.unwrap(), None);
        assert_eq!(teams::current_team_id(&pool, 9999).await.unwrap(), None, "no such user");
    }
}

#[tokio::test]
async fn picking_a_team_is_explicit() {
    for pool in databases().await {
        let (ada, bob) = (user(&pool, "ada@x.com").await, user(&pool, "bob@x.com").await);
        teams::create_team(&pool, ada, "First").await.unwrap();
        let second = teams::create_team(&pool, ada, "Second").await.unwrap();
        let other = teams::create_team(&pool, bob, "Other").await.unwrap();
        let s = MemorySession::default();

        assert_eq!(name(teams::current(&pool, &s, ada).await.unwrap()), "none", "no silent fallback to the first team");
        assert_eq!(teams::current_team_id(&pool, ada).await.unwrap(), None);
        assert_eq!(teams::switch(&pool, &s, ada, second.uuid).await.unwrap().map(|m| m.team), Some(second.clone()));
        assert_eq!(name(teams::current(&pool, &s, ada).await.unwrap()), "Second");
        assert_eq!(s.get(teams::CURRENT_TEAM), Some(second.id.into()), "cached");
        assert_eq!(
            teams::switch(&pool, &s, ada, other.uuid).await.unwrap(),
            None,
            "cannot pick a team you cannot open"
        );
        assert_eq!(teams::switch(&pool, &s, ada, Uuid::now_v7()).await.unwrap(), None, "nor one that doesn't exist");
        assert_eq!(name(teams::current(&pool, &s, ada).await.unwrap()), "Second");
        assert_eq!(teams::current_team_id(&pool, ada).await.unwrap(), Some(second.id), "stored for the user");
        let elsewhere = MemorySession::default();
        assert_eq!(
            name(teams::current(&pool, &elsewhere, ada).await.unwrap()),
            "Second",
            "a new session lands on the stored team"
        );
        assert_eq!(elsewhere.get(teams::CURRENT_TEAM), Some(second.id.into()), "and caches it");

        // Losing access clears the choice instead of picking another team.
        add_member(&pool, second.id, bob, "owner").await;
        remove_member(&pool, second.id, ada).await;
        assert_eq!(name(teams::current(&pool, &s, ada).await.unwrap()), "none");
        assert_eq!(teams::current_team_id(&pool, ada).await.unwrap(), None, "cleared");
        assert_eq!(s.get(teams::CURRENT_TEAM), None, "from the session too");
    }
}

#[tokio::test]
async fn the_session_cache_wins_and_a_stale_one_falls_back_to_the_stored_pick() {
    for pool in databases().await {
        let ada = user(&pool, "ada@x.com").await;
        let a = teams::create_team(&pool, ada, "A").await.unwrap();
        let b = teams::create_team(&pool, ada, "B").await.unwrap();
        teams::set_current_team_id(&pool, ada, Some(a.id)).await.unwrap();
        let s = MemorySession::default();
        s.put(teams::CURRENT_TEAM, b.id.into());
        assert_eq!(name(teams::current(&pool, &s, ada).await.unwrap()), "B", "this browser's pick");

        delete_team(&pool, b.id).await;
        assert_eq!(name(teams::current(&pool, &s, ada).await.unwrap()), "A", "the stored pick");
        assert_eq!(s.get(teams::CURRENT_TEAM), Some(a.id.into()), "re-cached");
        assert_eq!(teams::current_team_id(&pool, ada).await.unwrap(), Some(a.id), "kept");

        teams::clear_current(&pool, &s, ada).await.unwrap();
        assert_eq!(s.get(teams::CURRENT_TEAM), None);
        assert_eq!(name(teams::current(&pool, &s, ada).await.unwrap()), "none");
    }
}

#[tokio::test]
async fn guard_blocks_until_one_is_picked() {
    let page = |path| Visit { get: true, path_and_query: path, json: false };
    for pool in databases().await {
        let (ada, bob, cy) =
            (user(&pool, "ada@x.com").await, user(&pool, "bob@x.com").await, user(&pool, "cy@x.com").await);
        let team = teams::create_team(&pool, ada, "Acme").await.unwrap();
        let s = MemorySession::default();

        assert_eq!(
            teams::guard(&pool, &s, ada, page("/pools/create?tab=1")).await.unwrap(),
            Guard::Redirect("/teams/select")
        );
        let json = Visit { json: true, ..page("/pools/create") };
        assert_eq!(teams::guard(&pool, &s, ada, json).await.unwrap(), Guard::TeamRequired, "JSON: 409");
        let post = Visit { get: false, path_and_query: "/pools", json: false };
        assert_eq!(teams::guard(&pool, &s, ada, post).await.unwrap(), Guard::Redirect("/teams/select"));
        assert_eq!(s.get(teams::INTENDED), Some("/pools/create?tab=1".into()), "only GETs are remembered");

        teams::switch(&pool, &s, ada, team.uuid).await.unwrap().unwrap();
        assert_eq!(teams::intended(&s, "/"), "/pools/create?tab=1", "back to the page that asked");
        assert_eq!(teams::intended(&s, "/"), "/", "once");
        let Guard::Pass(m) = teams::guard(&pool, &s, ada, page("/pools/create")).await.unwrap() else { panic!() };
        assert_eq!((m.team.name.as_str(), m.role), ("Acme", Role::Owner), "selected: passes, with the team");

        // Removed from the selected team: back to the picker (Ada has another team).
        let other = teams::create_team(&pool, ada, "Other").await.unwrap();
        add_member(&pool, team.id, bob, "owner").await;
        remove_member(&pool, team.id, ada).await;
        assert_eq!(
            teams::guard(&pool, &s, ada, page("/pools/create")).await.unwrap(),
            Guard::Redirect("/teams/select")
        );
        assert_eq!(teams::current_team_id(&pool, ada).await.unwrap(), None, "the stale pick is cleared");

        // No team at all: create one instead of picking.
        delete_team(&pool, other.id).await;
        assert_eq!(
            teams::guard(&pool, &s, ada, page("/pools/create")).await.unwrap(),
            Guard::Redirect("/teams/create")
        );
        let fresh = MemorySession::default();
        assert_eq!(
            teams::guard(&pool, &fresh, cy, page("/")).await.unwrap(),
            Guard::Redirect("/teams/create"),
            "a brand-new user"
        );
    }
}

#[tokio::test]
async fn creating_a_team_picks_it() {
    for pool in databases().await {
        let ada = user(&pool, "ada@x.com").await;
        let s = MemorySession::default();
        teams::remember_intended(&s, "/pools/create");
        let team = teams::create_team(&pool, ada, "Lab").await.unwrap();
        let m = teams::membership(&pool, team.id, ada).await.unwrap().unwrap();
        teams::set_current(&pool, &s, ada, &m).await.unwrap();
        assert_eq!(teams::intended(&s, "/"), "/pools/create");
        assert_eq!(teams::current(&pool, &s, ada).await.unwrap(), Some(m));

        let other = teams::create_team(&pool, ada, "Lab 2").await.unwrap();
        let items = teams::picker(&pool, &s, ada).await.unwrap();
        let flags = items.iter().map(|i| (i.uuid, i.role, i.current)).collect::<Vec<_>>();
        assert_eq!(flags, [(team.uuid, Role::Owner, true), (other.uuid, Role::Owner, false)]);
    }
}

#[test]
fn roles_and_their_permissions() {
    for (role, key, manages) in
        [(Role::Owner, "owner", true), (Role::Admin, "admin", true), (Role::Member, "member", false)]
    {
        assert_eq!(role.key(), key);
        assert_eq!(Role::from_key(key), Some(role));
        assert_eq!(serde_json::to_value(role).unwrap(), key);
        assert_eq!(role.manages_pools(), manages);
        assert_eq!(role.opens_terminals(), manages);
    }
    assert_eq!(Role::from_key("Owner"), None);
}

#[test]
fn views_carry_uuids_only() {
    let uuid = Uuid::now_v7();
    let m = teams::Membership { team: teams::Team { id: 42, uuid, name: "Lab".into() }, role: Role::Admin };
    assert_eq!(
        serde_json::to_value(&m).unwrap(),
        serde_json::json!({ "team": { "uuid": uuid.to_string(), "name": "Lab" }, "role": "admin" })
    );
    let item = teams::TeamItem { uuid, name: "Lab".into(), role: Role::Member, current: true };
    assert_eq!(
        serde_json::to_value(&item).unwrap(),
        serde_json::json!({ "uuid": uuid.to_string(), "name": "Lab", "role": "member", "current": true })
    );
    assert_eq!(teams::team_required().to_string(), r#"{"error":"team_required"}"#);
}

#[test]
fn json_clients_but_not_inertia_visits_want_json() {
    assert!(teams::wants_json(Some("application/json"), false));
    assert!(teams::wants_json(Some("text/html, application/json"), false));
    assert!(!teams::wants_json(Some("application/json"), true), "Inertia gets the redirect");
    assert!(!teams::wants_json(Some("text/html"), false));
    assert!(!teams::wants_json(None, false));
}

/// The toolkit crate's roles, as intf defined them in `access.rs`.
mod toolkit {
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum TeamRole {
        Owner,
        Admin,
        Member,
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum OrgRole {
        Owner,
    }

    impl teams::Role for TeamRole {
        const OWNER: Self = Self::Owner;
        fn key(&self) -> &'static str {
            match self {
                Self::Owner => "owner",
                Self::Admin => "admin",
                Self::Member => "member",
            }
        }
        fn from_key(key: &str) -> Option<Self> {
            match key {
                "owner" => Some(Self::Owner),
                "admin" => Some(Self::Admin),
                "member" => Some(Self::Member),
                _ => None,
            }
        }
    }

    impl teams::Role for OrgRole {
        const OWNER: Self = Self::Owner;
        fn key(&self) -> &'static str {
            "owner"
        }
        fn from_key(key: &str) -> Option<Self> {
            (key == "owner").then_some(Self::Owner)
        }
    }

    impl teams::OrgRole for OrgRole {
        fn manages_teams(&self) -> bool {
            true
        }
    }

    pub type Teams = teams::Teams<teams::SqliteStore<TeamRole, OrgRole>>;

    pub fn on(pool: &sqlx::SqlitePool) -> Teams {
        teams::Teams::new(teams::SqliteStore::new(pool.clone()))
    }
}

#[tokio::test]
async fn reads_what_the_toolkit_wrote() {
    use ::teams::Store;
    // The toolkit writes on the schema it knew; then the upgrade runs; then we read.
    let sqlite = sqlite_pool_at(Some(TOOLKIT_SCHEMA)).await;
    let pool = Pool::Sqlite(sqlite.clone());
    let (ada, bob) = (toolkit_user(&sqlite, "ada@x.com").await, toolkit_user(&sqlite, "bob@x.com").await);
    let t = toolkit::on(&sqlite);
    let lab = t.create_team(ada, None, "Lab").await.unwrap();
    let ops = t.create_team(bob, None, "Ops").await.unwrap();
    t.add_member(&lab, bob, toolkit::TeamRole::Member).await.unwrap();
    t.store().set_current_team_id(bob, Some(lab.id)).await.unwrap();
    sqlx::migrate!("../../migrations").run(&sqlite).await.unwrap();

    let ours = teams::team_by_uuid(&pool, lab.uuid.as_uuid()).await.unwrap().unwrap();
    assert_eq!((ours.id, ours.name.as_str()), (lab.id, "Lab"));
    assert_eq!(teams::role(&pool, lab.id, ada).await.unwrap(), Some(Role::Owner));
    assert_eq!(teams::role(&pool, lab.id, bob).await.unwrap(), Some(Role::Member));
    let of = teams::teams_of(&pool, bob).await.unwrap();
    assert_eq!(
        of.iter().map(|m| (m.team.uuid, m.role)).collect::<Vec<_>>(),
        [(lab.uuid.as_uuid(), Role::Member), (ops.uuid.as_uuid(), Role::Owner)]
    );
    assert_eq!(
        teams::team_members(&pool, lab.id).await.unwrap(),
        [Member { user_id: ada, role: Role::Owner }, Member { user_id: bob, role: Role::Member }]
    );
    let s = MemorySession::default();
    assert_eq!(name(teams::current(&pool, &s, bob).await.unwrap()), "Lab", "the toolkit's stored pick");
}

#[tokio::test]
async fn the_toolkit_reads_what_we_wrote_after_a_rollback() {
    use ::teams::Store;
    let sqlite = sqlite_pool().await;
    let pool = Pool::Sqlite(sqlite.clone());
    let (ada, bob) = (user(&pool, "ada@x.com").await, user(&pool, "bob@x.com").await);
    let lab = teams::create_team(&pool, ada, "Lab").await.unwrap();
    let ops = teams::create_team(&pool, bob, "Ops").await.unwrap();
    add_member(&pool, lab.id, bob, Role::Admin.key()).await;
    let s = MemorySession::default();
    teams::switch(&pool, &s, bob, lab.uuid).await.unwrap().unwrap();

    // The toolkit can't read text uuids: the upgrade is one-way for the old code, unless the
    // migration is undone, which puts the rows back as it stored them.
    sqlx::migrate!("../../migrations").undo(&sqlite, TOOLKIT_SCHEMA).await.unwrap();
    let t = toolkit::on(&sqlite);
    let theirs = t.store().team_by_uuid(lab.uuid.into()).await.unwrap().unwrap();
    assert_eq!((theirs.id, theirs.name.as_str(), theirs.org_id), (lab.id, "Lab", None));
    assert_eq!(t.team_access(lab.id, ada).await.unwrap().map(|m| m.role), Some(toolkit::TeamRole::Owner));
    assert_eq!(t.team_access(lab.id, bob).await.unwrap().map(|m| m.role), Some(toolkit::TeamRole::Admin));
    let of = t.teams_of(bob).await.unwrap();
    assert_eq!(
        of.iter().map(|m| (m.team.uuid.as_uuid(), m.role)).collect::<Vec<_>>(),
        [(lab.uuid, toolkit::TeamRole::Admin), (ops.uuid, toolkit::TeamRole::Owner)]
    );
    assert_eq!(t.store().current_team_id(bob).await.unwrap(), Some(lab.id), "our pick, stored where the toolkit looks");
}
