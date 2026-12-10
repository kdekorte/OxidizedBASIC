# HTTPS GET example

A small form project demonstrating the nonvisual `HttpRequest` component. Press
**Fetch** to make an asynchronous HTTPS GET to `https://httpbin.org/get`; the
request includes `Accept`, a custom `User-Agent`, and `X-Example-Client` headers.
httpbin echoes the headers in its JSON response, which is displayed in the
multiline TextBox. The status label reports the HTTP status code or a transport
error.

Run it from the repository root with:

```sh
cargo run -p oxbasic_ide -- play examples/httpget/httpget.oxproj
```

The request needs an internet connection. TLS certificate verification stays
enabled. See [`docs/controls.md`](../../docs/controls.md#httprequest) for the
component's timeout, response-size limit, and other first-version constraints.