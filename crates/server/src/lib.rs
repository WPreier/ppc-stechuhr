// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Server-Bibliothek der PPC-Stechuhr.
//!
//! Aufbau und Entscheidungen: `docs/ARCHITECTURE.md`, `docs/adr/`.

pub mod admin;
pub mod api;
pub mod audit;
pub mod auth;
pub mod config;
pub mod crypto;
pub mod db;
pub mod http;
pub mod i18n;
pub mod net;
pub mod password;
pub mod proxy_protocol;
pub mod rbac;
pub mod sdnotify;
pub mod totp;
pub mod version;
