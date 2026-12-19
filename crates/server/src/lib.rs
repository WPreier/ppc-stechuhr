// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Server-Bibliothek der PPC-Stechuhr.
//!
//! Aufbau und Entscheidungen: `docs/ARCHITECTURE.md`, `docs/adr/`.

pub mod config;
pub mod db;
pub mod http;
pub mod net;
pub mod proxy_protocol;
pub mod sdnotify;
pub mod version;
