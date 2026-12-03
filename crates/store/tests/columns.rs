//! The domain types as model columns (`laravel::Newtype`, `laravel::Enum`, `db::Json`),
//! checked against the real schema on each database, with the restrictions pinned.

mod common;

use common::{NOW, memory, new_machine, new_pool};
use domain::{
    access::{AccessMode, Protocol, SelectorKind},
    alerts::{AlertKind, ChannelKind, DeliveryEvent, DeliveryStatus, NotificationTone},
    ids::UserId,
    join::JoinTokenKind,
    logs::{LogLevel, LogSourceKind},
    machines::{Arch, MachineKind, MachineStatus},
    mesh::{DisconnectReason, LinkPath, RollupSize, TerminalEndReason},
    rollouts::RolloutStatus,
    store::{MachineStore, PoolStore},
    time::Timestamp,
};
use laravel::{
    db,
    model::{create, model},
};
use serde::{Deserialize, Serialize};

/// `known_devices` as a model: typed ids and timestamps through `laravel::Newtype`.
#[model(table = "known_devices")]
struct Device {
    #[serde(skip)]
    user_id: UserId,
    #[key]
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

/// A public id as `laravel::Newtype` over `Uuid`: Laravel binds and reads a `Uuid` as text
/// except on Postgres, but our SQLite `uuid` columns are 16-byte BLOBs. On SQLite a lookup
/// by uuid matches nothing and reading one fails; on Postgres both work. Pinned: when this
/// starts failing on SQLite, Laravel learned BLOB uuids (see docs/models-plan.md, Findings).
#[laravel::test(app = common::memory_app)]
async fn uuid_newtypes_miss_blob_uuids_on_sqlite() {
    let db = memory().await;
    let p = db.store.create_pool(new_pool(db.team, "home"), NOW).await.expect("pool");
    let by_uuid = PoolRow::query().filter(PoolRow::uuid.eq(Public(p.uuid.0))).count().await;
    let read = PoolRow::query().filter(PoolRow::id.eq(p.id.0)).first().await;
    if common::postgres_url().is_some() {
        assert_eq!(by_uuid.expect("count"), 1);
        assert_eq!(read.expect("read").expect("row").uuid, Public(p.uuid.0));
    } else {
        assert_eq!(by_uuid.expect("count"), 0, "text never equals a BLOB");
        assert!(read.is_err(), "a 16-byte BLOB isn't a uuid string");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, laravel::Newtype)]
struct Public(uuid::Uuid);

#[model(table = "pools")]
struct PoolRow {
    id: i64,
    uuid: Public,
}

/// A JSON column read through `db::Json`: plain values read back, but a float inside a tagged
/// enum doesn't (serde_json's `arbitrary_precision`, which Laravel turns on; docs/json.md).
/// Pinned as the known restriction: when it reads back, delete this and the doc.
#[laravel::test(app = common::memory_app)]
async fn json_floats_in_tagged_enums_dont_read_back() {
    let _db = memory().await;
    create!(Setting { key: "ints", value: (Reading::Count { n: 3 }), changed_at: NOW }).await.expect("ints");
    // `create!` writes the row, then fails reading it back (it returns the stored row).
    let err = create!(Setting { key: "floats", value: (Reading::Temp { celsius: 21.5 }), changed_at: NOW })
        .await
        .expect_err("written, but can't read back");
    assert!(format!("{err:#}").contains("expected f64"), "{err:#}");
    assert_eq!(db::table("instance_settings").count().await.expect("count"), 2);

    let ints = Setting::query().filter(Setting::key.eq("ints")).first().await.expect("ints").expect("row");
    assert_eq!(ints.value, Reading::Count { n: 3 });
    let err = Setting::query().filter(Setting::key.eq("floats")).first().await.expect_err("can't read back");
    assert!(format!("{err:#}").contains("expected f64"), "{err:#}");

    // `updated_at` is ours (unix seconds, set by the store), not Laravel's clock: the field
    // has another name, so `#[model]` doesn't stamp it.
    let raw = db::table("instance_settings").filter(db::col("key").eq("ints")).value("updated_at").await;
    assert_eq!(raw.expect("updated_at"), Some(NOW.0));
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
    #[column("updated_at")]
    changed_at: Timestamp,
}
