' frmCanvas — the drawing surfaces, one tab page each:
'   Pen & Fill: DrawWidth, DrawStyle, FillColor and FillStyle shape what
'               Line, Circle, PSet and Print draw on a PictureBox.
'   Scale:      the same coordinates in every ScaleMode.
'   Surfaces:   the form itself, a Frame and an Image all draw too.

' Setting a combo's ListIndex raises its Click, as in VB; while the form is
' loading those clicks are held back until everything is set.
Dim Loading As Boolean

Sub Form_Load()
    Loading = True
    cboStyle.ListIndex = 0
    cboFill.ListIndex = 1
    cboFillCol.ListIndex = 0
    cboScale.ListIndex = 2
    Loading = False
    DrawSamples
End Sub

' ---- Pen & Fill ---------------------------------------------------------------

Sub hsbPenWidth_Change()
    DrawSamples
End Sub

Sub cboStyle_Click()
    If Loading = False Then DrawSamples
End Sub

Sub cboFill_Click()
    If Loading = False Then DrawSamples
End Sub

Sub cboFillCol_Click()
    If Loading = False Then DrawSamples
End Sub

Sub cmdSample_Click()
    DrawSamples
End Sub

' Redraw the sample sheet with whatever the pen and the fill are set to.
Sub DrawSamples()
    picArt.Cls
    picArt.DrawWidth = hsbPenWidth.Value
    picArt.DrawStyle = cboStyle.ListIndex
    picArt.FillStyle = cboFill.ListIndex
    picArt.FillColor = FillColour()
    picArt.Line (10, 10)-(280, 40), vbBlue
    picArt.Line (10, 55)-(280, 85), vbBlue, B
    picArt.Circle (60, 160), 45, vbBlue
    picArt.Line (150, 115)-(280, 205), vbBlue, BF
    picArt.PSet (290, 20), vbRed
    lblCanvasStatus.Caption = "Pen " & picArt.DrawWidth & " px, DrawStyle " & picArt.DrawStyle & ", FillStyle " & picArt.FillStyle
End Sub

Function FillColour() As Long
    Select Case cboFillCol.ListIndex
        Case 0
            FillColour = vbWhite
        Case 1
            FillColour = vbRed
        Case 2
            FillColour = vbGreen
        Case 3
            FillColour = vbBlue
        Case Else
            FillColour = vbYellow
    End Select
End Function

' Print puts text at CurrentX / CurrentY, and carries on from where it ends.
Sub cmdPenText_Click()
    picArt.CurrentX = 10
    picArt.CurrentY = 220
    picArt.Print "Print writes at CurrentX, CurrentY"
    picArt.Print "Text advances; the next Print carries on."
    lblCanvasStatus.Caption = "Text ended at CurrentX " & Int(picArt.CurrentX) & ", CurrentY " & Int(picArt.CurrentY)
End Sub

' ---- Scale --------------------------------------------------------------------

Sub cboScale_Click()
    If Loading = False Then
        picScale.ScaleMode = cboScale.ListIndex + 1
        ScaleDraw
    End If
End Sub

Sub cmdScaleDraw_Click()
    ScaleDraw
End Sub

' The same coordinates whatever the units: half the box across and down, a
' circle an eighth of the way in. ScaleWidth and ScaleHeight are in units too.
Sub ScaleDraw()
    Dim midX As Single
    Dim midY As Single
    Dim radius As Single
    Dim scaleW As Single
    Dim scaleH As Single
    picScale.Cls
    scaleW = picScale.ScaleWidth
    scaleH = picScale.ScaleHeight
    midX = scaleW / 2
    midY = scaleH / 2
    radius = scaleW / 8
    picScale.Line (0, 0)-(midX, midY), vbRed
    picScale.Circle (midX, midY), radius, vbBlue
    lblScaleOut.Caption = cboScale.Text & " scale units"
End Sub

Sub cmdScalePrint_Click()
    picScale.Print "ScaleWidth and ScaleHeight use the selected units"
End Sub

' ---- Surfaces -----------------------------------------------------------------

' The form itself: drawn under its controls, in the strip below the tabs.
Sub cmdFormDraw_Click()
    Me.Cls
    Me.Line (16, 392)-(370, 426), vbGreen, B
    Me.CurrentX = 24
    Me.CurrentY = 398
    Me.Print "The form itself is a drawing surface"
    lblCanvasStatus.Caption = "Drawn on the form, under its controls"
End Sub

Sub cmdFrameDraw_Click()
    fraPad.Cls
    fraPad.Line (10, 10)-(190, 150), vbRed, B
    fraPad.Circle (100, 80), 40, vbRed
    fraPad.CurrentX = 10
    fraPad.CurrentY = 152
    fraPad.Print "A Frame draws too"
    lblCanvasStatus.Caption = "Drawn on the Frame"
End Sub

Sub cmdImageDraw_Click()
    imgPad.Cls
    imgPad.Line (10, 10)-(190, 150), vbBlue, B
    imgPad.Circle (100, 80), 40, vbBlue
    imgPad.CurrentX = 10
    imgPad.CurrentY = 152
    imgPad.Print "And an Image, over its picture"
    lblCanvasStatus.Caption = "Drawn on the Image"
End Sub

Sub cmdSurfClear_Click()
    Me.Cls
    fraPad.Cls
    imgPad.Cls
    lblCanvasStatus.Caption = "All three surfaces cleared"
End Sub

Sub cmdClose_Click()
    Unload Me
End Sub
