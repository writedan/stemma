/*
 * Copyright (C) 2026 Daniel Joseph Michael Write
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License version 3. See the "LICENSE" file in the root of this project or <https://www.gnu.org/licenses/#AGPL> for details.
*/

//! The file routes (3c). `POST /blobs` uploads a file and returns
//! `{ hash, size }`; the hash is what a record's file field holds.
//! `GET /blobs/{hash}` downloads it, or the part a `Range` header asks for.
//!
//! Uploads are streamed to disk, so they aren't held to the 10 MiB limit on
//! other requests. There is no limit on a file's size (owner's decision,
//! 2026-12-12); only the disk's free space bounds it.

use crate::api::{error_response, method_not_allowed};
use crate::blobs::{self, BlobError, ByteRange, ByteStream};
use axum::body::Body;
use axum::extract::Path;
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures::TryStreamExt;

fn blob_error(e: BlobError) -> Response {
    let (status, code) = match &e {
        BlobError::NotFound(_) | BlobError::BadHash(_) => (StatusCode::NOT_FOUND, "not_found"),
        BlobError::BadRange => (StatusCode::RANGE_NOT_SATISFIABLE, "bad_range"),
        BlobError::Io(io) => {
            eprintln!("file store error: {io}");
            (StatusCode::INTERNAL_SERVER_ERROR, "file_store")
        }
    };
    error_response(status, code, e.to_string())
}

/// `POST /blobs`.
pub async fn upload_route(method: Method, body: Body) -> Response {
    if method != Method::POST {
        return method_not_allowed();
    }
    let stream: ByteStream = Box::pin(body.into_data_stream().map_err(std::io::Error::other));
    match blobs::store().put(stream).await {
        Ok(stored) => (StatusCode::CREATED, [(header::ETAG, format!("\"{}\"", stored.hash))], Json(stored)).into_response(),
        Err(e) => blob_error(e),
    }
}

/// `GET /blobs/{hash}`.
pub async fn download_route(Path(hash): Path<String>, method: Method, headers: HeaderMap) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return method_not_allowed();
    }
    let hash = hash.to_ascii_lowercase();
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(ByteRange::parse_header);
    let store = blobs::store();
    let read = match store.get(&hash, range).await {
        Ok(r) => r,
        Err(BlobError::BadRange) => {
            let total = store.stat(&hash).await.ok().flatten().map(|e| e.size).unwrap_or(0);
            let mut r = blob_error(BlobError::BadRange);
            if let Ok(v) = format!("bytes */{total}").parse() {
                r.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            return r;
        }
        Err(e) => return blob_error(e),
    };
    let partial = range.is_some();
    let mut res = Response::builder()
        .status(if partial { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK })
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CONTENT_LENGTH, read.len)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, format!("\"{hash}\""))
        .header(header::CACHE_CONTROL, "private, max-age=31536000, immutable");
    if partial {
        res = res.header(header::CONTENT_RANGE, format!("bytes {}-{}/{}", read.start, read.start + read.len - 1, read.total));
    }
    let body = if method == Method::HEAD { Body::empty() } else { Body::from_stream(read.body) };
    res.body(body).unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;

    const HELLO: &str = "185f8db32271fe25f561a6fc938b2e264306ec304eda518007d1764826381969";

    async fn text(r: Response) -> (StatusCode, HeaderMap, Vec<u8>) {
        let status = r.status();
        let headers = r.headers().clone();
        (status, headers, r.into_body().collect().await.unwrap().to_bytes().to_vec())
    }

    fn range(h: &str) -> HeaderMap {
        let mut m = HeaderMap::new();
        m.insert(header::RANGE, h.parse().unwrap());
        m
    }

    #[tokio::test]
    async fn files_go_up_and_come_back() {
        blobs::use_temp_store();
        let (status, _, body) = text(upload_route(Method::POST, Body::from("Hello")).await).await;
        assert_eq!(status, StatusCode::CREATED);
        let j: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(j, serde_json::json!({ "hash": HELLO, "size": 5 }));

        let (status, headers, body) = text(download_route(Path(HELLO.into()), Method::GET, HeaderMap::new()).await).await;
        assert_eq!((status, body.as_slice()), (StatusCode::OK, b"Hello".as_slice()));
        assert_eq!(headers[header::ACCEPT_RANGES], "bytes");

        let (status, headers, body) = text(download_route(Path(HELLO.into()), Method::GET, range("bytes=1-3")).await).await;
        assert_eq!((status, body.as_slice()), (StatusCode::PARTIAL_CONTENT, b"ell".as_slice()));
        assert_eq!(headers[header::CONTENT_RANGE], "bytes 1-3/5");

        let (status, headers, _) = text(download_route(Path(HELLO.into()), Method::GET, range("bytes=10-")).await).await;
        assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(headers[header::CONTENT_RANGE], "bytes */5");

        let (status, _, body) = text(download_route(Path(HELLO.into()), Method::HEAD, HeaderMap::new()).await).await;
        assert_eq!((status, body.len()), (StatusCode::OK, 0));

        let (status, _, _) = text(download_route(Path("0".repeat(64)), Method::GET, HeaderMap::new()).await).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _, _) = text(download_route(Path("..".into()), Method::GET, HeaderMap::new()).await).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
