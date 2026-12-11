' DataGrid scrollbar diagnostic: no network request is involved.
' The grid deliberately overflows vertically and horizontally.

Sub Form_Load()
    Dim r As Long
    ' The compact .oxform supplies only the header cell; allocate the body
    ' before filling it through TextMatrix.
    Grid1.Rows = 20
    For r = 1 To Grid1.Rows - 1
        Grid1.TextMatrix(r, 0) = "Row " & CStr(r)
        Grid1.TextMatrix(r, 1) = "This is column one, row " & CStr(r)
        Grid1.TextMatrix(r, 2) = "This is a deliberately long value in column two, row " & CStr(r)
    Next r
    lblStatus.Caption = "Ready. Click a track or drag either grey thumb."
    Print "GRID READY: TopRow=" & CStr(Grid1.TopRow) & " LeftCol=" & CStr(Grid1.LeftCol)
End Sub

Sub Grid1_Scroll()
    lblStatus.Caption = "Scroll event: TopRow=" & CStr(Grid1.TopRow) & "  LeftCol=" & CStr(Grid1.LeftCol)
    Print "GRID SCROLL: TopRow=" & CStr(Grid1.TopRow) & " LeftCol=" & CStr(Grid1.LeftCol)
End Sub