//! The domain types as model columns (`laravel::Newtype`, `laravel::Enum`, `db::Json`),
//! checked against the real schema on each database, with the restrictions pinned.

mod common;

use common::{NOW, memory, new_machine, new_pool};
use domain::{
    access::{AccessMode, Protocol, SelectorKind},
    alerts::{AlertKind, ChannelKind, DeliveryEvent, DeliveryStatus, NotificationTone},
    ids::{PoolUuid, UserId},
    join::JoinTokenKind,
    logs::{LogLevel, LogSourceKind},
    machines::{Arch, MachineKind, MachineStatus},
    mesh::{DisconnectReason, LinkPath, RollupSize, TerminalEndReason},
    rollouts::RolloutStatus,
    store::{MachineStore, PoolStore},
    time::{Stamp, Timestamp},
};
use laravel::{
    db,
    model::{create, model},
};
use serde::{Deserialize, Serialize};

/// `known_devices` as a model: typed ids and timestamps through `laravel::Newtype`.
#[model(table = "known_devices")]
struct Device {
    id: i64,
    #[serde(skip)]
    user_id: UserId,
    device: String,
    first_seen_at: Timestamp,
}

#[laravel::test(app = common::memory_app)]
async fn newtype_ids_and_timestamps_write_filter_and_read() {
    let db = memory().await;
    create!(Device { user_id: db.user, device: "Firefox on macOS", first_seen_at: NOW }).await.expect("a device");
    let found = Device::query().filter(Device::user_id.eq(db.user)).get().await.expect("read");
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].user_id, found[0].first_seen_at), (db.user, NOW));
    assert!(Device::query().filter(Device::user_id.eq(UserId(db.user.0 + 1))).first().await.expect("q").is_none());
}

/// Every enum stored in a column: Laravel writes and reads the serde name, which must be what
/// sqlx writes today.
#[laravel::test(app = common::memory_app)]
async fn enums_are_stored_as_sqlx_stores_them() {
    async fn same<T>(variants: &[T])
    where
        T: Serialize + Copy + Send + Sync + for<'q> sqlx::Encode<'q, sqlx::Sqlite> + sqlx::Type<sqlx::Sqlite>,
    {
        let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.expect("sqlite");
        for v in variants {
            let stored: String = sqlx::query_scalar("SELECT $1").bind(*v).fetch_one(&pool).await.expect("sqlx");
            assert_eq!(serde_json::to_value(v).expect("serde"), serde_json::Value::String(stored));
        }
    }
    same(&[AccessMode::AllowAll, AccessMode::DefaultDeny]).await;
    same(&[Protocol::Tcp, Protocol::Udp, Protocol::Icmp, Protocol::Any]).await;
    same(&[SelectorKind::AnyMachine, SelectorKind::Machine, SelectorKind::Label]).await;
    same(&[
        AlertKind::MachineOffline,
        AlertKind::MachineOnline,
        AlertKind::HubUnreachable,
        AlertKind::CpuHigh,
        AlertKind::MemoryHigh,
        AlertKind::DiskHigh,
        AlertKind::LinkDown,
        AlertKind::JoinFailed,
        AlertKind::FirewallFailed,
        AlertKind::AgentOutdated,
        AlertKind::MachineJoined,
    ])
    .await;
    same(&[ChannelKind::Email, ChannelKind::Discord, ChannelKind::Slack, ChannelKind::Ntfy, ChannelKind::Webhook])
        .await;
    same(&[DeliveryEvent::Opened, DeliveryEvent::Closed, DeliveryEvent::Test]).await;
    same(&[DeliveryStatus::Pending, DeliveryStatus::Sending, DeliveryStatus::Sent, DeliveryStatus::Failed]).await;
    same(&[NotificationTone::Ink, NotificationTone::Ok, NotificationTone::Warn, NotificationTone::Danger]).await;
    same(&[JoinTokenKind::SingleUse, JoinTokenKind::Reusable]).await;
    same(&[LogSourceKind::JournaldUnit, LogSourceKind::File]).await;
    same(&[LogLevel::Debug, LogLevel::Info, LogLevel::Notice, LogLevel::Warning, LogLevel::Error, LogLevel::Critical])
        .await;
    same(&[MachineKind::Linux, MachineKind::Mac, MachineKind::RaspberryPi]).await;
    same(&[
        MachineStatus::Joining,
        MachineStatus::Online,
        MachineStatus::Offline,
        MachineStatus::JoinFailed,
        MachineStatus::Removed,
    ])
    .await;
    same(&[Arch::X86_64, Arch::Aarch64, Arch::Armv7]).await;
    same(&[LinkPath::ViaHub, LinkPath::Direct, LinkPath::Relayed]).await;
    same(&[RollupSize::Minute, RollupSize::Hour]).await;
    same(&[
        DisconnectReason::AgentStopped,
        DisconnectReason::NetworkLost,
        DisconnectReason::ServerRestart,
        DisconnectReason::Replaced,
        DisconnectReason::Removed,
    ])
    .await;
    same(&[
        TerminalEndReason::Closed,
        TerminalEndReason::IdleTimeout,
        TerminalEndReason::Disconnected,
        TerminalEndReason::MachineOffline,
    ])
    .await;
    same(&[
        RolloutStatus::Pending,
        RolloutStatus::Updating,
        RolloutStatus::Done,
        RolloutStatus::RolledBack,
        RolloutStatus::Failed,
    ])
    .await;

    // And Laravel reads what sqlx wrote, through a model.
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let m = db.store.add_machine(new_machine(p.id, "a", 1), NOW).await.expect("machine");
    let row = Kinds::query().filter(Kinds::id.eq(m.id.0)).first().await.expect("read").expect("row");
    assert_eq!((row.kind, row.status), (MachineKind::Linux, MachineStatus::Joining));
}

#[model(table = "machines")]
struct Kinds {
    id: i64,
    kind: MachineKind,
    status: MachineStatus,
}

/// A public id (`laravel::Newtype` over `Uuid`) as a model column. Laravel binds and reads a
/// `Uuid` as text on SQLite and natively on Postgres, which is how we store them (since
/// `20261203000001`; they were 16-byte BLOBs on SQLite, which a model could neither find nor
/// read). So a model finds and reads what the store's raw SQL wrote, and the other way round.
#[laravel::test(app = common::memory_app)]
async fn uuid_newtypes_find_and_read_stored_uuids() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let by_uuid = PoolRow::query().filter(PoolRow::uuid.eq(p.uuid)).count().await;
    assert_eq!(by_uuid.expect("count"), 1);
    let read = PoolRow::query().filter(PoolRow::id.eq(p.id.0)).first().await.expect("read").expect("row");
    assert_eq!((read.uuid, Timestamp::from(read.created_at)), (p.uuid, NOW));
    assert!(PoolRow::query().filter(PoolRow::uuid.eq(PoolUuid::new())).first().await.expect("q").is_none());

    // A uuid a model wrote, found by the store.
    let moved = PoolUuid::new();
    db::table("pools")
        .filter(db::col("id").eq(p.id.0))
        .update(db::values! { uuid: moved })
        .await
        .expect("move the uuid");
    assert_eq!(db.store.find_pool(moved).await.expect("find").map(|f| f.id), Some(p.id));
}

#[model(table = "pools")]
struct PoolRow {
    id: i64,
    uuid: PoolUuid,
    created_at: laravel::time::Timestamp,
}

/// `created_at` and `updated_at` are Laravel's: a model stamps them (microseconds, UTC), and
/// the store's raw SQL reads and compares them through `Stamp` (whole seconds, the same text
/// format on SQLite, `timestamp` on Postgres), so the two kinds of rows compare as times.
#[laravel::test(app = common::memory_app)]
async fn laravel_timestamps_and_raw_sql_agree() {
    let db = memory().await;
    let home = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let stamped = create!(Setting { key: "k", value: (Reading::Count { n: 1 }) }).await.expect("setting");
    let raw: Stamp = store::run!(&db.pool, |p| {
        sqlx::query_scalar("SELECT updated_at FROM instance_settings WHERE key = 'k'").fetch_one(p).await
    })
    .expect("raw");
    assert_eq!(raw.0, Timestamp::from(stamped.updated_at));
    assert!(raw.0 < NOW, "NOW is in 2027");
    // The model's time (with a fraction) is before the store's (whole seconds), in SQL too.
    let later: i64 = store::run!(&db.pool, |p| {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM pools WHERE id = $1 AND created_at > (SELECT updated_at FROM instance_settings)",
        )
        .bind(home.id)
        .fetch_one(p)
        .await
    })
    .expect("compare");
    assert_eq!(later, 1);
}

/// A JSON column read through `db::Json`: plain values read back, but a float inside a tagged
/// enum doesn't (serde_json's `arbitrary_precision`, which Laravel turns on; docs/json.md).
/// Pinned as the known restriction: when it reads back, delete this and the doc.
#[laravel::test(app = common::memory_app)]
async fn json_floats_in_tagged_enums_dont_read_back() {
    let _db = memory().await;
    create!(Setting { key: "ints", value: (Reading::Count { n: 3 }) }).await.expect("ints");
    // `create!` writes the row, then fails reading it back (it returns the stored row).
    let err = create!(Setting { key: "floats", value: (Reading::Temp { celsius: 21.5 }) })
        .await
        .expect_err("written, but can't read back");
    assert!(format!("{err:#}").contains("expected f64"), "{err:#}");
    assert_eq!(db::table("instance_settings").count().await.expect("count"), 2);

    let ints = Setting::query().filter(Setting::key.eq("ints")).first().await.expect("ints").expect("row");
    assert_eq!(ints.value, Reading::Count { n: 3 });
    let err = Setting::query().filter(Setting::key.eq("floats")).first().await.expect_err("can't read back");
    assert!(format!("{err:#}").contains("expected f64"), "{err:#}");
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(tag = "kind")]
enum Reading {
    Count { n: i64 },
    Temp { celsius: f64 },
}

#[model(table = "instance_settings")]
struct Setting {
    #[key]
    key: String,
    value: Reading,
    /// Laravel's: stamped on create and update.
    updated_at: laravel::time::Timestamp,
}
