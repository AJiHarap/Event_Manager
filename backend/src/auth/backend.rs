use axum_login::{AuthnBackend, UserId};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::auth::{verify_password, AuthenticatedUser, Role};

#[derive(Debug, Clone)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

#[derive(Clone)]
pub struct PgAuthBackend {
    pool: PgPool,
}

impl PgAuthBackend {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
struct UserRow {
    id: Uuid,
    role_id: i16,
    username: String,
    email: Option<String>,
    full_name: String,
    password_hash: String,
    totp_enabled: bool,
    must_change_pw: bool,
    is_active: bool,
}

impl TryFrom<UserRow> for AuthenticatedUser {
    type Error = sqlx::Error;

    fn try_from(row: UserRow) -> Result<Self, Self::Error> {
        let role = Role::from_id(row.role_id)
            .ok_or_else(|| sqlx::Error::Protocol("unknown role_id in users".to_string()))?;
        Ok(Self {
            id: row.id,
            username: row.username,
            email: row.email,
            full_name: row.full_name,
            role,
            password_hash: row.password_hash,
            totp_enabled: row.totp_enabled,
            must_change_pw: row.must_change_pw,
            is_active: row.is_active,
        })
    }
}

impl AuthnBackend for PgAuthBackend {
    type User = AuthenticatedUser;
    type Credentials = Credentials;
    type Error = sqlx::Error;

    async fn authenticate(
        &self,
        creds: Self::Credentials,
    ) -> Result<Option<Self::User>, Self::Error> {
        let username = creds.username.trim().to_ascii_lowercase();
        let row: Option<UserRow> = sqlx::query_as(
            r#"
            SELECT id, role_id, username, email, full_name, password_hash,
                   totp_enabled, must_change_pw, is_active
            FROM users
            WHERE username = $1
            "#,
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await?;

        let Some(user_row) = row else {
            // Perform dummy verification work to reduce user-enumeration timing signal.
            let _ = verify_password(&creds.password, "$argon2id$v=19$m=19456,t=2,p=1$AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
            return Ok(None);
        };

        if !user_row.is_active {
            let _ = verify_password(&creds.password, &user_row.password_hash);
            return Ok(None);
        }

        if !verify_password(&creds.password, &user_row.password_hash) {
            return Ok(None);
        }

        let user = AuthenticatedUser::try_from(user_row)?;
        Ok(Some(user))
    }

    async fn get_user(&self, user_id: &UserId<Self>) -> Result<Option<Self::User>, Self::Error> {
        let row: Option<UserRow> = sqlx::query_as(
            r#"
            SELECT id, role_id, username, email, full_name, password_hash,
                   totp_enabled, must_change_pw, is_active
            FROM users
            WHERE id = $1 AND is_active = TRUE
            "#,
        )
        .bind(*user_id)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(AuthenticatedUser::try_from(r)?)),
            None => Ok(None),
        }
    }
}
