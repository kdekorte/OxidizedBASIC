' Press Fetch to retrieve httpbin.org's GET response over HTTPS.

Sub cmdFetch_Click()
    Dim requestHeaders As String
    Grid1.Rows = 2
    Grid1.TextMatrix(1, 0) = ""
    Grid1.TextMatrix(1, 1) = ""
    Grid1.TextMatrix(1, 2) = ""
    lblStatus.Caption = "Requesting https://httpbin.org/get..."
    cmdFetch.Enabled = False
    Http1.URL = "https://httpbin.org/get"
    requestHeaders = "Accept: application/json"
    requestHeaders = requestHeaders & vbCrLf & "User-Agent: OxidizedBASIC-httpget-example/1.0"
    requestHeaders = requestHeaders & vbCrLf & "X-Example-Client: OxidizedBASIC"
    Http1.Headers = requestHeaders
    Http1.Send
End Sub

Sub Http1_Complete()
    Dim response As Variant, keys As Variant, key As String
    Dim row As Long, rowCount As Long, keyIndex As Long
    response = JsonParse(Http1.ResponseText)
    keys = JsonKeys(response)
    rowCount = 0
    For keyIndex = 0 To JsonLength(keys) - 1
        key = CStr(JsonAt(keys, keyIndex))
        rowCount = rowCount + JsonValueRows(JsonGet(response, key))
    Next keyIndex

    Grid1.Rows = rowCount + 1
    Grid1.TextMatrix(0, 0) = "Key"
    Grid1.TextMatrix(0, 1) = "Nested key / index"
    Grid1.TextMatrix(0, 2) = "Value (JSON)"
    row = 1
    For keyIndex = 0 To JsonLength(keys) - 1
        key = CStr(JsonAt(keys, keyIndex))
        Call WriteJsonRows(JsonGet(response, key), key, row, key)
    Next keyIndex

    lblStatus.Caption = "HTTP status: " & CStr(Http1.StatusCode)
    lblStatus.Caption = lblStatus.Caption & " | JSON rows: " & CStr(rowCount)
    cmdFetch.Enabled = True
End Sub

Function JsonValueRows(value As Variant) As Long
    Dim keys As Variant, key As String, i As Long, total As Long
    If JsonType(value) = "object" Then
        keys = JsonKeys(value)
        If JsonLength(keys) = 0 Then
            JsonValueRows = 1
        Else
            For i = 0 To JsonLength(keys) - 1
                key = CStr(JsonAt(keys, i))
                total = total + JsonValueRows(JsonGet(value, key))
            Next i
            JsonValueRows = total
        End If
    ElseIf JsonType(value) = "array" Then
        If JsonLength(value) = 0 Then
            JsonValueRows = 1
        Else
            For i = 0 To JsonLength(value) - 1
                total = total + JsonValueRows(JsonAt(value, i))
            Next i
            JsonValueRows = total
        End If
    Else
        JsonValueRows = 1
    End If
End Function

Sub WriteJsonRows(value As Variant, path As String, ByRef row As Long, topKey As String)
    Dim keys As Variant, key As String, i As Long, childPath As String
    If JsonType(value) = "object" Then
        keys = JsonKeys(value)
        If JsonLength(keys) = 0 Then
            Grid1.TextMatrix(row, 0) = topKey
            Grid1.TextMatrix(row, 1) = path
            Grid1.TextMatrix(row, 2) = "{}"
            row = row + 1
        Else
            For i = 0 To JsonLength(keys) - 1
                key = CStr(JsonAt(keys, i))
                childPath = path & "." & key
                Call WriteJsonRows(JsonGet(value, key), childPath, row, topKey)
            Next i
        End If
    ElseIf JsonType(value) = "array" Then
        If JsonLength(value) = 0 Then
            Grid1.TextMatrix(row, 0) = topKey
            Grid1.TextMatrix(row, 1) = path
            Grid1.TextMatrix(row, 2) = "[]"
            row = row + 1
        Else
            For i = 0 To JsonLength(value) - 1
                childPath = path & "[" & CStr(i) & "]"
                Call WriteJsonRows(JsonAt(value, i), childPath, row, topKey)
            Next i
        End If
    Else
        Grid1.TextMatrix(row, 0) = topKey
        Grid1.TextMatrix(row, 1) = path
        Grid1.TextMatrix(row, 2) = JsonStringify(value)
        row = row + 1
    End If
End Sub

Sub Http1_Error()
    Grid1.Rows = 2
    Grid1.TextMatrix(1, 0) = ""
    Grid1.TextMatrix(1, 1) = ""
    Grid1.TextMatrix(1, 2) = ""
    lblStatus.Caption = "Request failed: " & Http1.ErrorDescription
    cmdFetch.Enabled = True
End Sub
