use std::sync::Arc;

use axum::{
    Extension, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, rejection::PathRejection},
    http::{StatusCode, header},
    middleware,
    response::Response,
    routing::get,
};
use relay_protocol::taste::paths;

use super::{
    error::ApiError,
    state::AppState,
    taste_routes::{BODY_LIMIT_BYTES, LIMIT_PICTURE, limit_route, map_error},
};
use crate::modules::{
    auth::AuthPorts,
    taste::{PictureService, TastePictures},
    uow::UnitOfWork,
};

pub fn picture_router<P, U, R>(state: AppState<P>, service: Arc<PictureService<U, R>>) -> Router
where
    P: AuthPorts,
    U: UnitOfWork + 'static,
    U::Tx: 'static,
    R: TastePictures<U::Tx> + 'static,
{
    Router::new()
        .route(paths::PICTURE, get(picture::<U, R>))
        .route_layer(middleware::from_fn_with_state(
            state,
            limit_route::<P, LIMIT_PICTURE>,
        ))
        .layer(DefaultBodyLimit::max(BODY_LIMIT_BYTES))
        .layer(Extension(service))
        .layer(middleware::from_fn(super::trace_route))
}

async fn picture<U, R>(
    Extension(service): Extension<Arc<PictureService<U, R>>>,
    hash: Result<Path<String>, PathRejection>,
) -> Result<Response, ApiError>
where
    U: UnitOfWork + 'static,
    U::Tx: 'static,
    R: TastePictures<U::Tx> + 'static,
{
    let Path(hash) = hash.map_err(|_| ApiError::InvalidRequest)?;
    let hash = parse_hash(&hash).ok_or(ApiError::InvalidRequest)?;
    let picture = service
        .picture(hash)
        .await
        .map_err(map_error)?
        .ok_or(ApiError::NotFound)?;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, picture.media_type)
        .header(
            header::CACHE_CONTROL,
            "private, max-age=31536000, immutable",
        )
        .body(Body::from(picture.bytes))
        .map_err(|_| ApiError::Internal)
}

fn parse_hash(hash: &str) -> Option<[u8; 32]> {
    let bytes = hash.as_bytes();
    if bytes.len() != 64
        || !bytes
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
    {
        return None;
    }
    let mut result = [0; 32];
    for (out, pair) in result.iter_mut().zip(bytes.as_chunks::<2>().0) {
        let digit = |b: u8| if b <= b'9' { b - b'0' } else { b - b'a' + 10 };
        *out = digit(pair[0]) * 16 + digit(pair[1]);
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::parse_hash;

    #[test]
    fn hash_requires_lowercase_hex_of_exact_length() {
        assert_eq!(parse_hash(&"ab".repeat(32)), Some([0xab; 32]));
        assert!(parse_hash(&"AB".repeat(32)).is_none());
        assert!(parse_hash(&"a".repeat(63)).is_none());
        assert!(parse_hash(&"g".repeat(64)).is_none());
    }
}
