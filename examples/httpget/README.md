# HTTPS GET example

A small form project demonstrating the nonvisual `HttpRequest` component. Press
**Fetch** to make an asynchronous HTTPS GET to `https://httpbin.org/get`; the
request includes `Accept`, a custom `User-Agent`, and `X-Example-Client` headers.
The response is parsed with `JsonParse` and flattened into a three-column
DataGrid: the top-level key, nested key/index path, and value. Nested objects
and arrays get separate rows (for example, `headers.Accept`) and scalar values
are formatted with `JsonStringify`. Both grid scrollbars appear when the
response is larger than the visible area; click an empty part of a scrollbar
track to page the grid, or drag its horizontal or vertical thumb to inspect the
other columns or rows. The status label reports the HTTP status code or a
transport error.

Run it from the repository root with:

```sh
cargo run -p oxbasic_ide -- play examples/httpget/httpget.oxproj
```

The request needs an internet connection. TLS certificate verification stays
enabled. See [`docs/controls.md`](../../docs/controls.md#httprequest) for the
component's timeout, response-size limit, and other first-version constraints.
