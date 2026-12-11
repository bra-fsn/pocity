//! Sign-in, the session cookie, and logout.

mod jwt;
mod mail;
mod routes;

pub(crate) use jwt::{cookie_token, issue, set_cookie, should_refresh, verify};
pub(crate) use routes::{render_name_parts, router};

/// Session claims after the signature check.
pub(crate) use jwt::SessionToken;

/// The JWT secret shipped in `.env.example`. Anyone can read it.
pub const DEV_JWT_SECRET: &str = "dev-only-not-for-production-jwt-secret";

/// Refuses a secret that is too short, or the shipped dev secret unless `dev`
/// (`TERRA_DEV=1`) is set.
///
/// # Errors
///
/// Returns an error naming the problem; the secret is never printed.
pub fn check_jwt_secret(secret: &str, dev: bool) -> anyhow::Result<()> {
    if secret.len() < 16 {
        anyhow::bail!("jwt secret is too short");
    }
    if secret == DEV_JWT_SECRET && !dev {
        anyhow::bail!("JWT_SECRET is the shipped dev secret; set a real one or TERRA_DEV=1");
    }
    Ok(())
}

/// `true` when `TERRA_DEV` is `1`.
#[must_use]
pub fn dev_mode() -> bool {
    std::env::var("TERRA_DEV").is_ok_and(|value| value == "1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dev_secret_needs_terra_dev() {
        assert!(check_jwt_secret(DEV_JWT_SECRET, false).is_err());
        assert!(check_jwt_secret(DEV_JWT_SECRET, true).is_ok());
        assert!(check_jwt_secret("a-real-secret-of-sufficient-length", false).is_ok());
        assert!(check_jwt_secret("short", true).is_err());
    }
}
