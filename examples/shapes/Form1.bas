' Shapes -- lines, boxes and circles drawn on a PictureBox when Draw is pressed.
'
' A companion to the fractal sample: the same one-form layout, but the picture
' is built from shapes rather than pixels. Press Draw. A timer adds one group of
' shapes at each tick, so the picture grows on screen. Stop (or closing the
' window) ends a draw in progress.

Dim pw As Long, ph As Long, stage As Long

Sub Form_Load()
    tmrShapes.Enabled = False
    lblStatus.Caption = "Press Draw."
End Sub

Sub cmdDraw_Click()
    pw = 640
    ph = 480
    stage = 0
    cmdDraw.Enabled = False
    picShapes.Cls
    lblStatus.Caption = "Drawing shapes..."
    tmrShapes.Enabled = True
End Sub

' One group of shapes per tick: grid, rays, circles, then boxes. The timer is
' stopped after the last group.
Sub tmrShapes_Timer()
    stage = stage + 1
    If stage = 1 Then
        DrawGrid
        lblStatus.Caption = "Grid"
    ElseIf stage = 2 Then
        DrawRays
        lblStatus.Caption = "Rays"
    ElseIf stage = 3 Then
        DrawCircles
        lblStatus.Caption = "Circles"
    ElseIf stage = 4 Then
        DrawBoxes
        lblStatus.Caption = "Shapes (" & pw & " x " & ph & ")"
        tmrShapes.Enabled = False
        cmdDraw.Enabled = True
    End If
End Sub

' a grid of lines across the picture, every 40 pixels
Sub DrawGrid()
    Dim i As Long
    For i = 0 To pw Step 40
        picShapes.Line (i, 0)-(i, ph - 1), RGB(70, 70, 110)
    Next i
    For i = 0 To ph Step 40
        picShapes.Line (0, i)-(pw - 1, i), RGB(70, 70, 110)
    Next i
End Sub

' rays from the centre to the edge, each a different colour
Sub DrawRays()
    Dim i As Long, cx As Long, cy As Long
    cx = pw \ 2
    cy = ph \ 2
    For i = 0 To 15
        picShapes.Line (cx, cy)-(cx + (i - 8) * 30, cy + 220 - Abs(i - 8) * 20), Pal(i * 16)
    Next i
End Sub

' concentric circles around the centre
Sub DrawCircles()
    Dim r As Long, cx As Long, cy As Long
    cx = pw \ 2
    cy = ph \ 2
    For r = 20 To 200 Step 20
        picShapes.Circle (cx, cy), r, Pal(r \ 20 * 30)
    Next r
End Sub

' a filled box in the top-left corner and an outlined box in the bottom-right
Sub DrawBoxes()
    picShapes.Line (20, 20)-(120, 90), RGB(220, 60, 60), BF
    picShapes.Line (pw - 120, ph - 90)-(pw - 20, ph - 20), RGB(60, 200, 90), B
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
