' Press Fetch to retrieve httpbin.org's GET response over HTTPS.

Sub cmdFetch_Click()
    txtResponse.Text = ""
    lblStatus.Caption = "Requesting https://httpbin.org/get..."
    cmdFetch.Enabled = False
    Http1.URL = "https://httpbin.org/get"
    Http1.Headers = "Accept: application/json" & vbCrLf & "User-Agent: OxidizedBASIC-httpget-example/1.0" & vbCrLf & "X-Example-Client: OxidizedBASIC"
    Http1.Send
End Sub

Sub Http1_Complete()
    txtResponse.Text = Http1.ResponseText
    lblStatus.Caption = "HTTP status: " & CStr(Http1.StatusCode)
    cmdFetch.Enabled = True
End Sub

Sub Http1_Error()
    txtResponse.Text = ""
    lblStatus.Caption = "Request failed: " & Http1.ErrorDescription
    cmdFetch.Enabled = True
End Sub