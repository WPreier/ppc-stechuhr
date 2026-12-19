// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Versions- und Herstellerangaben.

use serde::Serialize;

/// Produktversion aus `Cargo.toml` (gleich der Datei `VERSION`).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Version der REST-API.
pub const API_VERSION: &str = "v1";
/// Version des Konfigurationsschemas.
pub const CONFIG_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Serialize)]
pub struct VersionInfo {
    pub service: &'static str,
    pub version: &'static str,
    pub api: &'static str,
    pub config_schema: u32,
    pub db_schema: Option<i32>,
    pub vendor: &'static str,
    pub web: &'static str,
    pub license: &'static str,
}

impl VersionInfo {
    #[must_use]
    pub fn new(db_schema: Option<i32>) -> Self {
        Self {
            service: "stechuhrd",
            version: VERSION,
            api: API_VERSION,
            config_schema: CONFIG_SCHEMA_VERSION,
            db_schema,
            vendor: "Penguin Power Communication, Ing. Wolfgang Preier",
            web: "https://ppc.at",
            license: "Apache-2.0",
        }
    }
}
