#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../common/mod.rs"]
mod common;
#[path = "../../../../crates/database-adapters/tests/support/mod.rs"]
mod support;

mod backup;
mod cli;
mod encryption;
mod mariadb;
mod mongo;
mod mysql;
mod profiles;
mod remote;
mod restore;
mod schedule;
mod sqlite;
mod test_connection;
