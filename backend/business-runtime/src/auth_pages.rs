use std::sync::Arc;

use axum::{
    Form, Router,
    extract::{Query, State},
    http::{HeaderName, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use ensambria_core_identity_auth_contracts::AuthenticationFailure;
use serde::Deserialize;

use crate::http::{ApiState, authentication_error_status};

const INVALID_LINK_TEXT: &str =
    "Este enlace no es válido, ya expiró o ya fue utilizado. Solicita uno nuevo desde ENSAMBRIA.";

#[derive(Deserialize)]
struct AuthLinkQuery {
    token: String,
}

#[derive(Deserialize)]
struct VerifyEmailForm {
    token: String,
}

#[derive(Deserialize)]
struct ResetPasswordForm {
    token: String,
    new_password: String,
}

pub(crate) fn router() -> Router<Arc<ApiState>> {
    Router::new()
        .route(
            "/verify-email",
            get(verify_email_page).post(verify_email_submit),
        )
        .route(
            "/reset-password",
            get(reset_password_page).post(reset_password_submit),
        )
        .route("/auth-links.js", get(auth_links_script))
}

async fn verify_email_page(Query(query): Query<AuthLinkQuery>) -> Response {
    if !is_valid_token(&query.token) {
        return page(
            StatusCode::BAD_REQUEST,
            message_page("Enlace inválido", INVALID_LINK_TEXT),
        );
    }

    let body = format!(
        r#"<h1>Confirma tu correo</h1>
<p>Para activar tu cuenta de ENSAMBRIA, confirma que tienes acceso a esta dirección de correo.</p>
<form method="post" action="/verify-email">
<input type="hidden" name="token" value="{}">
<button type="submit">Confirmar mi correo</button>
</form>"#,
        query.token
    );
    page(StatusCode::OK, page_document("Confirma tu correo", &body))
}

async fn verify_email_submit(
    State(state): State<Arc<ApiState>>,
    Form(form): Form<VerifyEmailForm>,
) -> Response {
    if !is_valid_token(&form.token) {
        return page(
            StatusCode::BAD_REQUEST,
            message_page("Enlace inválido", INVALID_LINK_TEXT),
        );
    }

    match state.auth.verify_email(&form.token).await {
        Ok(_) => page(
            StatusCode::OK,
            message_page(
                "Correo confirmado",
                "Tu dirección de correo quedó verificada. Ya puedes iniciar sesión en ENSAMBRIA.",
            ),
        ),
        Err(error) => page(
            authentication_error_status(&error),
            message_page("No se pudo confirmar el correo", INVALID_LINK_TEXT),
        ),
    }
}

async fn reset_password_page(Query(query): Query<AuthLinkQuery>) -> Response {
    if !is_valid_token(&query.token) {
        return page(
            StatusCode::BAD_REQUEST,
            message_page("Enlace inválido", INVALID_LINK_TEXT),
        );
    }

    let body = format!(
        r#"<h1>Restablece tu contraseña</h1>
<p>Elige una contraseña nueva. Debe tener al menos 12 caracteres.</p>
<form method="post" action="/reset-password">
<input type="hidden" name="token" value="{}">
<label for="new_password">Nueva contraseña</label>
<input id="new_password" name="new_password" type="password" minlength="12" maxlength="1024" autocomplete="new-password" required>
<button type="submit">Guardar contraseña</button>
</form>"#,
        query.token
    );
    page(
        StatusCode::OK,
        page_document("Restablece tu contraseña", &body),
    )
}

async fn reset_password_submit(
    State(state): State<Arc<ApiState>>,
    Form(form): Form<ResetPasswordForm>,
) -> Response {
    if !is_valid_token(&form.token) {
        return page(
            StatusCode::BAD_REQUEST,
            message_page("Enlace inválido", INVALID_LINK_TEXT),
        );
    }

    match state
        .auth
        .complete_recovery(&form.token, &form.new_password)
        .await
    {
        Ok(_) => page(
            StatusCode::OK,
            message_page(
                "Contraseña actualizada",
                "Tu contraseña fue restablecida. Ya puedes iniciar sesión en ENSAMBRIA con tu nueva contraseña.",
            ),
        ),
        Err(error) => page(
            authentication_error_status(&error),
            message_page(
                "No se pudo restablecer la contraseña",
                "El enlace no es válido, ya expiró o ya fue utilizado. Solicita un nuevo enlace de recuperación desde ENSAMBRIA.",
            ),
        ),
    }
}

async fn auth_links_script() -> Response {
    let script = r#"(() => {
  const url = new URL(window.location.href);
  if (url.searchParams.has('token')) {
    url.search = '';
    window.history.replaceState(null, '', url.pathname);
  }
})();
"#;
    let mut response = (StatusCode::OK, script).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/javascript; charset=utf-8"),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, max-age=0"),
    );
    response.headers_mut().insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    response
}

fn is_valid_token(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn message_page(title: &str, message: &str) -> String {
    let body = format!("<h1>{title}</h1><p>{message}</p>");
    page_document(title, &body)
}

fn page_document(title: &str, body: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="es">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<script src="/auth-links.js" defer></script>
<title>{title} · ENSAMBRIA</title>
</head>
<body>
<main>
{body}
</main>
</body>
</html>"#
    )
}

fn page(status: StatusCode, document: String) -> Response {
    let mut response = (status, Html(document)).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, max-age=0"),
    );
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    headers.insert(
        HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        HeaderName::from_static("x-frame-options"),
        HeaderValue::from_static("DENY"),
    );
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(
            "default-src 'none'; script-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'; object-src 'none'",
        ),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::{is_valid_token, message_page, page, page_document};
    use axum::http::StatusCode;

    const VALID_TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn accepts_only_64_character_hex_tokens() {
        assert!(is_valid_token(VALID_TOKEN));
        assert!(!is_valid_token("short"));
        assert!(!is_valid_token(&format!("{VALID_TOKEN}0")));
        assert!(!is_valid_token(
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdeg"
        ));
    }

    #[test]
    fn auth_pages_use_only_same_origin_forms_and_token_cleanup_script() {
        let verify = page_document(
            "Confirma tu correo",
            r#"<form method="post" action="/verify-email"></form>"#,
        );
        let reset = page_document(
            "Restablece tu contraseña",
            r#"<form method="post" action="/reset-password"><input name="new_password"></form>"#,
        );

        assert!(verify.contains(r#"action="/verify-email""#));
        assert!(reset.contains(r#"action="/reset-password""#));
        assert!(reset.contains(r#"name="new_password""#));
        assert!(verify.contains(r#"<script src="/auth-links.js" defer></script>"#));
        assert!(reset.contains(r#"<script src="/auth-links.js" defer></script>"#));
    }

    #[test]
    fn auth_page_responses_disable_caching_framing_and_referrers() {
        let response = page(StatusCode::OK, message_page("Prueba", "Contenido"));
        let headers = response.headers();

        assert_eq!(
            headers
                .get("cache-control")
                .and_then(|value| value.to_str().ok()),
            Some("no-store, max-age=0")
        );
        assert_eq!(
            headers
                .get("referrer-policy")
                .and_then(|value| value.to_str().ok()),
            Some("no-referrer")
        );
        assert_eq!(
            headers
                .get("x-frame-options")
                .and_then(|value| value.to_str().ok()),
            Some("DENY")
        );
        assert!(headers.contains_key("content-security-policy"));
    }
}
