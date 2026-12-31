//! JSON errors returned by the HTTP API.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kinworth_app::CommandError;

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub body: CommandError,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &str, detail: impl Into<String>) -> Self {
        Self {
            status,
            body: CommandError::new(code, detail),
        }
    }

    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "authentication required",
        )
    }

    pub fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", "admin access required")
    }

    pub fn read_only() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "read_only",
            "this account may look at the ledger and not change it",
        )
    }

    pub fn cross_site() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "cross_site",
            "this request comes from another website",
        )
    }

    pub fn invalid_password() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "invalid_password",
            "invalid password",
        )
    }

    pub fn too_many_attempts() -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_attempts",
            "too many login attempts",
        )
    }

    pub fn locked(state: &str) -> Self {
        Self::new(StatusCode::LOCKED, "locked", format!("ledger is {state}"))
    }

    pub fn password_too_short() -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "password_too_short",
            "password must be at least 10 characters",
        )
    }

    pub fn invalid_recovery_key() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "invalid_recovery_key",
            "invalid recovery key",
        )
    }

    pub fn invalid_setup_code() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "invalid_setup_code",
            "the setup code from the server log is missing or wrong",
        )
    }

    pub fn setup_required() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "needs_setup",
            "set a household password before signing in",
        )
    }

    pub fn kms_mode() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "vault_kms_mode",
            "OpenBao KMS mode does not use a household vault password",
        )
    }

    pub fn openbao_locked() -> Self {
        Self::new(
            StatusCode::LOCKED,
            "openbao_locked",
            "the vault is locked until OpenBao can unlock it",
        )
    }
}

impl From<CommandError> for ApiError {
    fn from(err: CommandError) -> Self {
        let status = status_for_code(&err.code);
        Self { status, body: err }
    }
}

/// HTTP status for a stable error code.
///
/// Only a storage failure is the server's fault. An upstream price or FX
/// provider that fails is a bad gateway. Everything else is input the ledger
/// rejected, including codes this function has never seen.
pub fn status_for_code(code: &str) -> StatusCode {
    match code {
        "unknown_account"
        | "unknown_crypto"
        | "unknown_member"
        | "unknown_manual"
        | "unknown_expense"
        | "unknown_goal"
        | "unknown_saving"
        | "unknown_cashflow_category"
        | "unknown_institution"
        | "unknown_security"
        | "unknown_isin_alias"
        | "unknown_pillar2_entry"
        | "unknown_cash_entry"
        | "unknown_export" => StatusCode::NOT_FOUND,
        "database" | "unsupported_schema" => StatusCode::INTERNAL_SERVER_ERROR,
        "provider_unavailable" => StatusCode::BAD_GATEWAY,
        "too_many_attempts" => StatusCode::TOO_MANY_REQUESTS,
        "locked" => StatusCode::LOCKED,
        "invalid_password" | "invalid_recovery_key" | "unauthorized" => StatusCode::UNAUTHORIZED,
        "forbidden" => StatusCode::FORBIDDEN,
        "unknown_user" => StatusCode::NOT_FOUND,
        "last_admin"
        | "admin_lockout"
        | "admin_groups_lockout"
        | "duplicate_username"
        | "duplicate_oidc_subject" => StatusCode::CONFLICT,
        "needs_setup" => StatusCode::CONFLICT,
        _ => StatusCode::BAD_REQUEST,
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejected_input_is_a_client_error_and_storage_is_a_server_error() {
        for code in [
            "invalid_position_kind",
            "broker_mismatch",
            "invalid_isin",
            "invalid_date",
            "invalid_price",
            "invalid_source",
            "invalid_fx_rate",
            "invalid_timezone",
            "missing_price",
            "missing_fx",
            "invalid_request",
            "duplicate_crypto",
            "a_code_added_later",
        ] {
            assert_eq!(status_for_code(code), StatusCode::BAD_REQUEST, "{code}");
        }
        for code in [
            "unknown_security",
            "unknown_isin_alias",
            "unknown_account",
            "unknown_institution",
        ] {
            assert_eq!(status_for_code(code), StatusCode::NOT_FOUND, "{code}");
        }
        assert_eq!(
            status_for_code("provider_unavailable"),
            StatusCode::BAD_GATEWAY
        );
        for code in ["database", "unsupported_schema"] {
            assert_eq!(
                status_for_code(code),
                StatusCode::INTERNAL_SERVER_ERROR,
                "{code}"
            );
        }
    }
}
