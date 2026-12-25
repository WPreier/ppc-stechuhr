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
    /// Decide on other people's absences and submitted months.
    DecideTeam,
    /// Decide on one's own absences and months, and with `ManageHours` change one's own accounts.
    DecideOwn,
    /// Set target hours and holiday entitlement, book on the accounts.
    ManageHours,
    /// Create and change projects, tasks and tags.
    ManageProjects,
    /// Invite members, change roles, deactivate.
    ManageMembers,
    /// Settings of the tenant (e.g. location stamps, time zone).
    ManageOrg,
    /// See hourly rates and the amounts that follow from them. Not for managers and members.
    ViewAmounts,
    /// See the budgets of projects in hours and what is used of them; amounts also need `ViewAmounts`.
    ViewBudgets,
    /// See who is present, on a break or away right now; times and hours also need `ViewTeam`.
    ViewPresence,
    /// Set hourly rates; see and set cost rates, which come close to wages.
    ManageRates,
    /// Stamp for other people at a shared terminal (kiosk mode, later).
    KioskClock,
}

impl Permission {
    /// Rights that a tenant can give to managers and accounting or take from them, with their names in the
    /// settings. Everything else is fixed, above all that members see only their own times and that only
    /// owners and administrators manage members and settings.
    pub const GRANTABLE: [(&'static str, Self); 7] = [
        ("correct_team", Self::CorrectTeam),
        ("decide_team", Self::DecideTeam),
        ("decide_own", Self::DecideOwn),
        ("manage_projects", Self::ManageProjects),
        ("manage_hours", Self::ManageHours),
        ("view_amounts", Self::ViewAmounts),
        ("manage_rates", Self::ManageRates),
    ];

    /// What a tenant can give to members, by settings of its own.
    const PUBLIC: [(&'static str, Self); 2] =
        [("view_budgets", Self::ViewBudgets), ("view_presence", Self::ViewPresence)];

    /// All rights that clients have to know, with their names.
    pub const NAMED: [(&'static str, Self); 6] = [
        ("track_own", Self::TrackOwn),
        ("view_team", Self::ViewTeam),
        ("view_budgets", Self::ViewBudgets),
        ("view_presence", Self::ViewPresence),
        ("manage_members", Self::ManageMembers),
        ("manage_org", Self::ManageOrg),
    ];
}

/// A role with what the tenant granted to it.
#[derive(Debug, Clone)]
pub struct Rights {
    pub role: Role,
    granted: Vec<Permission>,
}

impl Rights {
    /// `granted` are names as in `Permission::GRANTABLE`; they only matter for managers and accounting.
    /// A tenant can only grant `Permission::PUBLIC` to members.
    #[must_use]
    pub fn new(role: Role, granted: &[String]) -> Self {
        let known = Permission::GRANTABLE
            .iter()
            .chain(&Permission::PUBLIC)
            .filter(|(name, _)| granted.iter().any(|g| g == name));
        Self { role, granted: known.map(|(_, p)| *p).collect() }
    }

    #[must_use]
    pub fn allows(&self, p: Permission) -> bool {
        let adjustable = matches!(self.role, Role::Manager | Role::Accountant);
        if adjustable && Permission::GRANTABLE.iter().any(|(_, g)| *g == p) {
            // Whoever sets rates sees them.
            let implied = p == Permission::ViewAmounts && self.granted.contains(&Permission::ManageRates);
            return implied || self.granted.contains(&p);
        }
        let public =
            self.role == Role::Member && Permission::PUBLIC.iter().any(|(_, g)| *g == p) && self.granted.contains(&p);
        public || self.role.allows(p)
    }

    /// Names of everything this member may do.
    #[must_use]
    pub fn names(&self) -> Vec<&'static str> {
        let all = Permission::NAMED.iter().chain(&Permission::GRANTABLE);
        all.filter(|(_, p)| self.allows(*p)).map(|(name, _)| *name).collect()
    }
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

    /// The defaults; what counts for a member is `Rights::allows`.
    #[must_use]
    pub fn allows(self, p: Permission) -> bool {
        use Permission as P;
        match self {
            Self::Owner => true,
            Self::Admin => !matches!(p, P::KioskClock),
            Self::Manager => {
                matches!(
                    p,
                    P::ClockOwn
                        | P::TrackOwn
                        | P::ViewTeam
                        | P::ViewBudgets
                        | P::ViewPresence
                        | P::CorrectTeam
                        | P::DecideTeam
                        | P::ManageProjects
                )
            }
            Self::Member => matches!(p, P::ClockOwn | P::TrackOwn),
            Self::Accountant => {
                matches!(p, P::ClockOwn | P::TrackOwn | P::ViewTeam | P::ViewBudgets | P::ViewPresence | P::ViewAmounts)
            }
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
    const ALL_PERMS: [Permission; 15] = [
        P::ClockOwn,
        P::TrackOwn,
        P::ViewTeam,
        P::CorrectTeam,
        P::DecideTeam,
        P::DecideOwn,
        P::ManageHours,
        P::ManageProjects,
        P::ManageMembers,
        P::ManageOrg,
        P::ViewAmounts,
        P::ManageRates,
        P::KioskClock,
        P::ViewBudgets,
        P::ViewPresence,
    ];

    #[test]
    fn matrix_is_fixed() {
        // Rows: roles as in ALL_ROLES, columns: permissions as in ALL_PERMS.
        let expected = [
            [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1], // owner
            [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 1, 1], // admin
            [1, 1, 1, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 1, 1], // manager
            [1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], // member
            [1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 1], // accountant
            [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0], // kiosk
        ];
        for (r, row) in ALL_ROLES.iter().zip(expected) {
            for (p, want) in ALL_PERMS.iter().zip(row) {
                assert_eq!(r.allows(*p), want == 1, "{r:?} {p:?}");
            }
        }
    }

    #[test]
    fn only_managers_and_accounting_can_be_adjusted() {
        let all: Vec<String> = P::GRANTABLE.iter().map(|(name, _)| (*name).to_owned()).collect();
        for role in ALL_ROLES {
            let adjustable = matches!(role, Role::Manager | Role::Accountant);
            for p in ALL_PERMS {
                let grantable = P::GRANTABLE.iter().any(|(_, g)| *g == p);
                let (full, none) = (Rights::new(role, &all).allows(p), Rights::new(role, &[]).allows(p));
                let expected = if adjustable && grantable { (true, false) } else { (role.allows(p), role.allows(p)) };
                assert_eq!((full, none), expected, "{role:?} {p:?}");
            }
        }
        let unknown = Rights::new(Role::Manager, &["manage_org".into(), "manage_rates".into()]);
        assert_eq!(
            unknown.names(),
            ["track_own", "view_team", "view_budgets", "view_presence", "view_amounts", "manage_rates"]
        );
        for (name, p) in P::PUBLIC {
            let public = |role| Rights::new(role, &[name.into()]).allows(p);
            assert_eq!(ALL_ROLES.map(public), [true, true, true, true, true, false], "{name}");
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
