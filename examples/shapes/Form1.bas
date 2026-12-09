' Shapes -- lines, boxes and circles drawn on a PictureBox when Draw is pressed.
'
' A companion to the fractal sample: the same one-form layout, but the picture
' is built from shapes rather than pixels. Press Draw. Each group of shapes is
' drawn, then DoEvents shows the picture so far, and lets Stop (or closing the
' window) end a draw in progress.

Sub Form_Load()
    lblStatus.Caption = "Press Draw."
End Sub

Sub cmdDraw_Click()
    DrawShapes 640, 480
End Sub

' Draw the shapes over a pw x ph picture.
Sub DrawShapes(pw As Long, ph As Long)
    Dim i As Long, cx As Long, cy As Long, r As Long

    cmdDraw.Enabled = False
    picShapes.Cls
    lblStatus.Caption = "Drawing shapes..."

    ' a grid of lines across the picture
    For i = 0 To pw Step 40
        picShapes.Line (i, 0)-(i, ph - 1), RGB(70, 70, 110)
    Next i
    For i = 0 To ph Step 40
        picShapes.Line (0, i)-(pw - 1, i), RGB(70, 70, 110)
    Next i
    lblStatus.Caption = "Grid"
    DoEvents

    ' rays from the centre to the edge, each a different colour
    cx = pw \ 2
    cy = ph \ 2
    For i = 0 To 15
        picShapes.Line (cx, cy)-(cx + (i - 8) * 30, cy + 220 - Abs(i - 8) * 20), Pal(i * 16)
    Next i
    lblStatus.Caption = "Rays"
    DoEvents

    ' concentric circles around the centre
    For r = 20 To 200 Step 20
        picShapes.Circle (cx, cy), r, Pal(r \ 20 * 30)
    Next r
    lblStatus.Caption = "Circles"
    DoEvents

    ' a filled box and an outlined box in the corners
    picShapes.Line (20, 20)-(120, 90), RGB(220, 60, 60), BF
    picShapes.Line (pw - 120, ph - 90)-(pw - 20, ph - 20), RGB(60, 200, 90), B
    lblStatus.Caption = "Boxes"
    DoEvents

    lblStatus.Caption = "Shapes (" & pw & " x " & ph & ")"
    cmdDraw.Enabled = True
End Sub

' A colour for index n (0 to 255): a ramp through the colours of the rainbow,
' the same palette the fractal sample uses.
Function Pal(n As Long) As Long
    Dim seg As Long, f As Long
    seg = (n \ 43) Mod 6
    f = (n Mod 43) * 6
    Select Case seg
        Case 0
            Pal = RGB(255, f, 0)
        Case 1
            Pal = RGB(255 - f, 255, 0)
        Case 2
            Pal = RGB(0, 255, f)
        Case 3
            Pal = RGB(0, 255 - f, 255)
        Case 4
            Pal = RGB(f, 0, 255)
        Case Else
            Pal = RGB(255, 0, 255 - f)
    End Select
End Function
