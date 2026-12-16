//! Serve a route-selected file over HTTP: the answer codec lives in the
//! aio-rs-net battery crate; this is the core's `Req`-shaped entry point.
/// Serve the file at `path`, a path the app chose (never a raw request
/// path: keeping it inside a folder is the caller's job), as a blob is:
/// GET/HEAD only (405), Range, a weak mtime+size `ETag` (304), `nosniff`,
/// `Content-Security-Policy: sandbox`, `no-transform` (a resumed download
/// never glues raw bytes onto a compressed start). Typed by an inert type
/// unless `content_type` says. Missing or a folder: 404.
pub async fn serve_file(
    req: &super::Req,
    path: impl AsRef<std::path::Path>,
    content_type: Option<&str>,
) -> super::Reply {
    aio_net::http::serve_file(req.method(), &req.headers, path, content_type).await
}
