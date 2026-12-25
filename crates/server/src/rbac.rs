// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Roles and permissions per tenant (docs/SECURITY.md, section access control).
//!
//! Every request to tenant endpoints checks the membership and exactly one
//! permission. The matrix is defined centrally here and pinned by tests.

use std::str::FromStr;

use crate::i18n::op;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Owner,
    Admin,
    Manager,
    Member,
    Accountant,
    Kiosk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// Own stamps (in/out/break).
    ClockOwn,
    /// Own time entries and timers.
    TrackOwn,
    /// Read projects, clients and members of the tenant as well as other people's times.
    ViewTeam,
    /// Add, change or void other people's time entries with a reason.
    CorrectTeam,
    /// Create and change projects, tasks and tags.
    ManageProjects,
    /// Invite members, change roles, deactivate.
    ManageMembers,
    /// Settings of the tenant (e.g. location stamps, time zone).
    ManageOrg,
    /// See hourly rates and the amounts that follow from them. Not for managers and members.
    ViewAmounts,
    /// Set hourly rates; see and set cost rates, which come close to wages.
    ManageRates,
    /// Stamp for other people at a shared terminal (kiosk mode, later).
    KioskClock,
}

impl Role {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::Manager => "manager",
            Self::Member => "member",
            Self::Accountant => "accountant",
            Self::Kiosk => "kiosk",
        }
    }

    #[must_use]
    pub fn allows(self, p: Permission) -> bool {
        use Permission as P;
        match self {
            Self::Owner => true,
            Self::Admin => !matches!(p, P::KioskClock),
            Self::Manager => matches!(p, P::ClockOwn | P::TrackOwn | P::ViewTeam | P::CorrectTeam | P::ManageProjects),
            Self::Member => matches!(p, P::ClockOwn | P::TrackOwn),
            Self::Accountant => matches!(p, P::ClockOwn | P::TrackOwn | P::ViewTeam | P::ViewAmounts),
            Self::Kiosk => matches!(p, P::KioskClock),
        }
    }

    /// May this role grant the role `target`? Nobody grants more rights than they have;
    /// only an `owner` grants `owner`.
    #[must_use]
    pub fn may_assign(self, target: Role) -> bool {
        match self {
            Self::Owner => true,
            Self::Admin => target != Self::Owner,
            _ => false,
        }
    }
}

impl FromStr for Role {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "owner" => Self::Owner,
            "admin" => Self::Admin,
            "manager" => Self::Manager,
            "member" => Self::Member,
            "accountant" => Self::Accountant,
            "kiosk" => Self::Kiosk,
            _ => return Err(op("err.role", &[("role", &format_args!("{s:?}"))])),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Permission as P;

    const ALL_ROLES: [Role; 6] = [Role::Owner, Role::Admin, Role::Manager, Role::Member, Role::Accountant, Role::Kiosk];
    const ALL_PERMS: [Permission; 10] = [
        P::ClockOwn,
        P::TrackOwn,
        P::ViewTeam,
        P::CorrectTeam,
        P::ManageProjects,
        P::ManageMembers,
        P::ManageOrg,
        P::ViewAmounts,
        P::ManageRates,
        P::KioskClock,
    ];

    #[test]
    fn matrix_is_fixed() {
        // Rows: roles as in ALL_ROLES, columns: permissions as in ALL_PERMS.
        let expected = [
            [1, 1, 1, 1, 1, 1, 1, 1, 1, 1], // owner
            [1, 1, 1, 1, 1, 1, 1, 1, 1, 0], // admin
            [1, 1, 1, 1, 1, 0, 0, 0, 0, 0], // manager
            [1, 1, 0, 0, 0, 0, 0, 0, 0, 0], // member
            [1, 1, 1, 0, 0, 0, 0, 1, 0, 0], // accountant
            [0, 0, 0, 0, 0, 0, 0, 0, 0, 1], // kiosk
        ];
        for (r, row) in ALL_ROLES.iter().zip(expected) {
            for (p, want) in ALL_PERMS.iter().zip(row) {
                assert_eq!(r.allows(*p), want == 1, "{r:?} {p:?}");
            }
        }
    }

    #[test]
    fn roles_roundtrip_and_assignment() {
        for r in ALL_ROLES {
            assert_eq!(r.as_str().parse::<Role>().unwrap(), r);
        }
        assert!("root".parse::<Role>().is_err());
        assert!(Role::Owner.may_assign(Role::Owner));
        assert!(!Role::Admin.may_assign(Role::Owner));
        assert!(Role::Admin.may_assign(Role::Manager));
        assert!(!Role::Manager.may_assign(Role::Member));
    }
}
