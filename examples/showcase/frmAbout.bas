' frmAbout — the showcase's second form, opened by Form1's About button.
' It shows what the first form told it, and closes itself with Unload Me.

Sub Form_Load()
    lblNote.Caption = "Form_Load ran before this window opened."
    lblScreen.Caption = "Screen: " & CStr(Screen.Width) & " x " & CStr(Screen.Height) & " twips"
    lblApp.Caption = "App: " & App.EXEName & " " & App.Major & "." & App.Minor & "." & App.Revision
    lblEnvironment.Caption = "PATH: " & Left(Environ("PATH"), 48)
    lblClock.Caption = "Date: " & Format(Date, "yyyy-mm-dd") & "   Time: " & Format(Time, "hh:nn:ss")
    lblNow.Caption = "Now: " & Format(Now, "hh:nn:ss") & "   Timer: " & CStr(Int(Timer)) & "s since midnight"
End Sub

Sub cmdClose_Click()
    Unload Me
End Sub

Sub cmdHide_Click()
    ' Hide keeps the form's state; About... shows it again as it was
    Me.Hide
End Sub
