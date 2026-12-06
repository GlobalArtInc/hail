use sqlx::PgConnection;
use uuid::Uuid;

use super::problem::Problem;
use crate::store::users::UserStatus;
use crate::store::{OrgScope, StoreError, admin_user_changes, admin_users};

pub fn last_admin() -> Problem<'static> {
    Problem::coded_conflict("last_admin", "This is the last active administrator")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admins(Vec<(Uuid, UserStatus)>);

impl Admins {
    pub async fn lock(
        connection: &mut PgConnection,
        scope: &OrgScope,
    ) -> Result<Admins, StoreError> {
        admin_users::lock_admins(&mut *connection, scope).await?;
        Ok(Admins(
            admin_user_changes::current_admins(connection, scope).await?,
        ))
    }

    pub fn is_active(&self, id: Uuid) -> bool {
        self.0
            .iter()
            .any(|(admin, status)| *admin == id && *status == UserStatus::Active)
    }

    pub fn last_active(&self, id: Uuid) -> bool {
        self.is_active(id)
            && !self
                .0
                .iter()
                .any(|(admin, status)| *admin != id && *status == UserStatus::Active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_active_holders_of_the_role_count() {
        let id = Uuid::from_u128;
        let admins = Admins(vec![
            (id(1), UserStatus::Active),
            (id(2), UserStatus::Disabled),
        ]);
        assert!(admins.is_active(id(1)) && !admins.is_active(id(2)));
        assert!(admins.last_active(id(1)));
        assert!(!admins.last_active(id(2)) && !admins.last_active(id(3)));
        let two = Admins(vec![
            (id(1), UserStatus::Active),
            (id(4), UserStatus::Active),
        ]);
        assert!(!two.last_active(id(1)));
    }
}
