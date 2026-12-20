//! Fine-grained access control (issue #1122).
//!
//! Roles grant a baseline permission set; individual users may hold extra
//! grants, and an explicit deny always wins over both role and grant, so a
//! compromised or suspended account can be cut off from one capability
//! without changing its role. Authorization is deny-by-default: an unknown
//! principal, or a permission nobody granted, is refused.
//!
//! This lives in the services crate (the workspace backend). The older
//! role/permission sketch under the repository-root `src/auth/` is not part
//! of any workspace crate and is not compiled, so it cannot protect the API.

use std::collections::HashSet;
use std::fmt;

/// A single capability that can be granted, denied, and checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Permission {
    Read,
    Write,
    Delete,
    ManageUsers,
    ManageRoles,
    ViewAuditLog,
    ManageRateLimits,
    ManageSecrets,
}

impl Permission {
    pub fn as_str(&self) -> &'static str {
        match self {
            Permission::Read => "read",
            Permission::Write => "write",
            Permission::Delete => "delete",
            Permission::ManageUsers => "manage_users",
            Permission::ManageRoles => "manage_roles",
            Permission::ViewAuditLog => "view_audit_log",
            Permission::ManageRateLimits => "manage_rate_limits",
            Permission::ManageSecrets => "manage_secrets",
        }
    }

    pub fn from_str(value: &str) -> Option<Permission> {
        match value.trim().to_ascii_lowercase().as_str() {
            "read" => Some(Permission::Read),
            "write" => Some(Permission::Write),
            "delete" => Some(Permission::Delete),
            "manage_users" => Some(Permission::ManageUsers),
            "manage_roles" => Some(Permission::ManageRoles),
            "view_audit_log" => Some(Permission::ViewAuditLog),
            "manage_rate_limits" => Some(Permission::ManageRateLimits),
            "manage_secrets" => Some(Permission::ManageSecrets),
            _ => None,
        }
    }

    pub fn all() -> &'static [Permission] {
        &[
            Permission::Read,
            Permission::Write,
            Permission::Delete,
            Permission::ManageUsers,
            Permission::ManageRoles,
            Permission::ViewAuditLog,
            Permission::ManageRateLimits,
            Permission::ManageSecrets,
        ]
    }
}

/// Baseline roles. `Auditor` is read-only plus audit-log access, for
/// compliance reviewers who must not be able to mutate state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Admin,
    Operator,
    Auditor,
    Viewer,
}

impl Role {
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::Operator => "operator",
            Role::Auditor => "auditor",
            Role::Viewer => "viewer",
        }
    }

    pub fn from_str(value: &str) -> Option<Role> {
        match value.trim().to_ascii_lowercase().as_str() {
            "admin" => Some(Role::Admin),
            "operator" => Some(Role::Operator),
            "auditor" => Some(Role::Auditor),
            "viewer" => Some(Role::Viewer),
            _ => None,
        }
    }

    pub fn permissions(&self) -> HashSet<Permission> {
        match self {
            Role::Admin => Permission::all().iter().copied().collect(),
            Role::Operator => [
                Permission::Read,
                Permission::Write,
                Permission::ManageRateLimits,
            ]
            .into_iter()
            .collect(),
            Role::Auditor => [Permission::Read, Permission::ViewAuditLog]
                .into_iter()
                .collect(),
            Role::Viewer => [Permission::Read].into_iter().collect(),
        }
    }

    pub fn has_permission(&self, permission: Permission) -> bool {
        self.permissions().contains(&permission)
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An authenticated principal: a role plus per-user grants and denies.
#[derive(Debug, Clone)]
pub struct User {
    pub id: String,
    pub role: Role,
    pub grants: HashSet<Permission>,
    pub denies: HashSet<Permission>,
}

impl User {
    pub fn new(id: impl Into<String>, role: Role) -> Self {
        User {
            id: id.into(),
            role,
            grants: HashSet::new(),
            denies: HashSet::new(),
        }
    }

    pub fn grant(&mut self, permission: Permission) {
        self.grants.insert(permission);
    }

    pub fn deny(&mut self, permission: Permission) {
        self.denies.insert(permission);
    }

    /// Effective permissions: (role ∪ grants) − denies.
    pub fn effective_permissions(&self) -> HashSet<Permission> {
        let mut perms = self.role.permissions();
        perms.extend(self.grants.iter().copied());
        for denied in &self.denies {
            perms.remove(denied);
        }
        perms
    }

    pub fn has_permission(&self, permission: Permission) -> bool {
        if self.denies.contains(&permission) {
            return false;
        }
        self.role.has_permission(permission) || self.grants.contains(&permission)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    Unauthenticated,
    Forbidden(Permission),
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuthError::Unauthenticated => f.write_str("authentication required"),
            AuthError::Forbidden(p) => write!(f, "missing permission: {}", p.as_str()),
        }
    }
}

impl std::error::Error for AuthError {}

/// Deny-by-default authorization check.
pub fn authorize(user: Option<&User>, required: Permission) -> Result<(), AuthError> {
    match user {
        None => Err(AuthError::Unauthenticated),
        Some(u) if u.has_permission(required) => Ok(()),
        Some(_) => Err(AuthError::Forbidden(required)),
    }
}

/// HTTP status for an authorization outcome: 401 / 403 / 200.
pub fn status_for(result: &Result<(), AuthError>) -> u16 {
    match result {
        Ok(()) => 200,
        Err(AuthError::Unauthenticated) => 401,
        Err(AuthError::Forbidden(_)) => 403,
    }
}

/// Endpoint guard: the handler runs only when the principal holds the
/// required permission.
pub fn require_permission<F, T>(
    user: Option<&User>,
    required: Permission,
    handler: F,
) -> Result<T, AuthError>
where
    F: FnOnce(&User) -> T,
{
    authorize(user, required)?;
    let user = user.expect("authorize guarantees a user");
    Ok(handler(user))
}

/// Assign a role. Only `ManageRoles` holders (admins by default) may do
/// this, and nobody may change their own role — that path is how a
/// compromised admin would lock out the remaining admins.
pub fn assign_role(actor: Option<&User>, target: &mut User, new_role: Role) -> Result<(), AuthError> {
    authorize(actor, Permission::ManageRoles)?;
    let actor = actor.expect("authorize guarantees a user");
    if actor.id == target.id {
        return Err(AuthError::Forbidden(Permission::ManageRoles));
    }
    target.role = new_role;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_baselines_are_least_privilege() {
        assert!(Role::Admin.has_permission(Permission::ManageSecrets));
        assert!(Role::Operator.has_permission(Permission::Write));
        assert!(!Role::Operator.has_permission(Permission::Delete));
        assert!(!Role::Operator.has_permission(Permission::ManageRoles));
        assert!(Role::Auditor.has_permission(Permission::ViewAuditLog));
        assert!(!Role::Auditor.has_permission(Permission::Write));
        assert!(!Role::Viewer.has_permission(Permission::Write));
    }

    #[test]
    fn deny_overrides_role_and_grant() {
        let mut user = User::new("u1", Role::Admin);
        user.grant(Permission::Delete);
        user.deny(Permission::Delete);
        assert!(!user.has_permission(Permission::Delete));
        assert_eq!(
            authorize(Some(&user), Permission::Delete),
            Err(AuthError::Forbidden(Permission::Delete))
        );
    }

    #[test]
    fn grant_extends_role() {
        let mut user = User::new("u1", Role::Viewer);
        assert!(!user.has_permission(Permission::ViewAuditLog));
        user.grant(Permission::ViewAuditLog);
        assert!(user.has_permission(Permission::ViewAuditLog));
    }

    #[test]
    fn unauthenticated_is_401_and_forbidden_is_403() {
        assert_eq!(status_for(&authorize(None, Permission::Read)), 401);
        let viewer = User::new("u1", Role::Viewer);
        assert_eq!(
            status_for(&authorize(Some(&viewer), Permission::Write)),
            403
        );
        assert_eq!(status_for(&authorize(Some(&viewer), Permission::Read)), 200);
    }

    #[test]
    fn guard_only_runs_handler_when_authorized() {
        let viewer = User::new("u1", Role::Viewer);
        let mut ran = false;
        let result = require_permission(Some(&viewer), Permission::Write, |_| {
            ran = true;
        });
        assert!(result.is_err());
        assert!(!ran);
    }

    #[test]
    fn only_admins_assign_roles_and_never_their_own() {
        let admin = User::new("a1", Role::Admin);
        let operator = User::new("o1", Role::Operator);
        let mut target = User::new("u2", Role::Viewer);

        assert!(assign_role(Some(&operator), &mut target, Role::Admin).is_err());
        assert_eq!(target.role, Role::Viewer);

        assert!(assign_role(Some(&admin), &mut target, Role::Operator).is_ok());
        assert_eq!(target.role, Role::Operator);

        let mut self_target = User::new("a1", Role::Admin);
        assert!(assign_role(Some(&admin), &mut self_target, Role::Viewer).is_err());
        assert_eq!(self_target.role, Role::Admin);
    }

    #[test]
    fn permission_and_role_names_round_trip() {
        for p in Permission::all() {
            assert_eq!(Permission::from_str(p.as_str()), Some(*p));
        }
        for r in [Role::Admin, Role::Operator, Role::Auditor, Role::Viewer] {
            assert_eq!(Role::from_str(r.as_str()), Some(r));
        }
        assert_eq!(Permission::from_str("everything"), None);
        assert_eq!(Role::from_str("superuser"), None);
    }
}
