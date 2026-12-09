' Waving Flag -- a US flag rippling on a PictureBox, ported from the QB64 demo
' usflag2.bas. The flag is drawn once into a hidden source picture (picSource),
' with Line BF for the stripes and the canton and PSet for the stars. Each frame
' then warps that picture onto picFlag: every output pixel samples the source at
' a position moved by a sine wave, blends its four neighbours with Point, and
' shades itself by the slope of the wave, so the folds look lit.
' Press Wave; Stop ends it.

Dim pw As Long, ph As Long, t As Double
Dim sw As Long, sh As Long, a As Double
Dim pi As Double
' the flag, unwaved: sw * sh RGB() Longs, row by row, read by the warp
Dim src() As Long

Sub Form_Load()
    pw = 640
    ph = 480
    ' Match usflag2.bas: a 570x300 flag centered in the 640x480 frame.
    sw = 570
    sh = 300
    a = sh / 7
    pi = 4 * Atn(1)
    ReDim src(sw * sh - 1)
    t = 0
    tmrFlag.Enabled = False
    picSource.Visible = False
    DrawSource
    lblStatus.Caption = "Press Wave."
End Sub

' Draw the flag, unwaved, into the array src: white field, seven red stripes,
' the blue canton and its stars.
Sub DrawSource()
    Dim x As Long, y As Long, k As Long, j As Long
    Dim stripe As Long, col As Long
    Dim cx As Double, cy As Double, ux As Double
    For y = 0 To sh - 1
        stripe = Int(y * 13 / sh)
        For x = 0 To sw - 1
            If stripe Mod 2 = 0 Then
                col = RGB(190, 30, 45)
            Else
                col = RGB(255, 255, 255)
            End If
            If x < sw * 2 / 5 And stripe < 7 Then
                col = RGB(60, 60, 150)
            End If
            src(y * sw + x) = col
        Next x
    Next y
    ' the stars, laid out as the original does: nine rows across the canton, the
    ' odd rows with 6 stars and the even rows with 5, 50 in all
    ux = sw * 2 / 60
    For k = 1 To 9
        cy = k * sh * 7 / 130
        If k Mod 2 = 1 Then
            For j = 0 To 5
                cx = (2 * j + 1) * ux
                DrawStar cx, cy, 9
            Next j
        Else
            For j = 1 To 5
                cx = 2 * j * ux
                DrawStar cx, cy, 9
            Next j
        End If
    Next k
End Sub

' One five-pointed star of the canton, centred on (cx, cy) with outer radius r.
' Its outline is the original's: five points at the angles starf uses. A pixel
' is inside the star when a ray from it crosses the outline an odd number of
' times (the even-odd rule). Inside pixels are set in src.
Sub DrawStar(cx As Double, cy As Double, r As Double)
    Dim px(9) As Double, py(9) As Double
    Dim i As Long, x As Long, y As Long
    Dim ang As Double, inner As Double
    inner = r * 0.382
    ' ten vertices: outer points at the odd steps, inner points between them
    For i = 0 To 9
        ang = i * pi / 5 + pi / 2
        If i Mod 2 = 0 Then
            px(i) = cx + r * Cos(ang)
            py(i) = cy - r * Sin(ang)
        Else
            px(i) = cx + inner * Cos(ang)
            py(i) = cy - inner * Sin(ang)
        End If
    Next i
    For y = Int(cy - r) To Int(cy + r)
        For x = Int(cx - r) To Int(cx + r)
            If InStar(x + 0.5, y + 0.5, px, py) Then
                src(y * sw + x) = RGB(255, 255, 255)
            End If
        Next x
    Next y
End Sub

' Whether (x, y) lies inside the ten-vertex polygon px, py (even-odd rule).
Function InStar(x As Double, y As Double, px() As Double, py() As Double) As Boolean
    Dim i As Long, j As Long, inside As Boolean
    inside = False
    j = 9
    For i = 0 To 9
        If (py(i) > y) <> (py(j) > y) Then
            If x < (px(j) - px(i)) * (y - py(i)) / (py(j) - py(i)) + px(i) Then
                inside = Not inside
            End If
        End If
        j = i
    Next i
    InStar = inside
End Function


Sub cmdWave_Click()
    cmdWave.Enabled = False
    tmrFlag.Enabled = True
    lblStatus.Caption = "Waving..."
End Sub

Sub cmdStop_Click()
    tmrFlag.Enabled = False
    cmdWave.Enabled = True
    lblStatus.Caption = "Stopped."
End Sub

' One frame: advance the wave and warp the flag onto picFlag
Sub tmrFlag_Timer()
    t = t + 0.2
    WarpFlag
End Sub

' Warp picSource onto picFlag. Each output pixel (x, y) reads the source at a
' point moved by the wave, takes a bilinear blend of the four source pixels around
' that point, and is shaded by the wave's slope. The result is built in a Long
' array and written to picFlag with one SetPixels call, not a PSet per pixel.
Sub WarpFlag()
    Dim x As Long, y As Long, n As Long
    Dim sx As Double, sy As Double
    Dim x0 As Double, y0 As Double
    Dim xx As Double, yy As Double, z As Double, dz As Double
    Dim ix As Long, iy As Long, dx As Double, dy As Double
    Dim tl As Long, tr As Long, bl As Long, br As Long
    Dim r As Double, g As Double, b As Double
    Dim buf(pw * ph - 1) As Long
    x0 = (pw - sw) / 2
    y0 = (ph - sh) / 2
    ' One flat pixel loop lets the JIT keep the source and destination arrays
    ' in one buffer for the whole frame, instead of copying them once per row.
    For n = 0 To pw * ph - 1
        x = n Mod pw
        y = Int(n / pw)
        buf(n) = 0
        sx = x - x0
        sy = y - y0 + a * 0.707
        If sx >= 0 And sx < sw + a * 0.707 And sy >= 0 And sy <= sh + a * 0.707 Then
            x = Int(sx)
            y = Int(sy)
            ' the wave: a height that grows toward the free edge, and its slope
            z = (0.1 + 0.4 * (x / sw)) * a * Sin(x / 35 - y / 70 - t) + 0.5 * a
            dz = 50 * a * Cos(x / 35 - y / 70 - t) / 35
            xx = x + z * 0.707 - a * 0.707
            yy = y - z * 0.707
            ix = Int(xx)
            iy = Int(yy)
            If ix >= 0 And ix < sw - 1 And iy >= 0 And iy < sh - 1 Then
                tl = src(iy * sw + ix)
                tr = src(iy * sw + ix + 1)
                bl = src((iy + 1) * sw + ix)
                br = src((iy + 1) * sw + ix + 1)
                dx = xx - ix
                dy = yy - iy
                r = (1 - dy) * ((1 - dx) * (tl Mod 256) + dx * (tr Mod 256)) + dy * ((1 - dx) * (bl Mod 256) + dx * (br Mod 256))
                g = (1 - dy) * ((1 - dx) * (tl \ 256 Mod 256) + dx * (tr \ 256 Mod 256)) + dy * ((1 - dx) * (bl \ 256 Mod 256) + dx * (br \ 256 Mod 256))
                b = (1 - dy) * ((1 - dx) * (tl \ 65536) + dx * (tr \ 65536)) + dy * ((1 - dx) * (bl \ 65536) + dx * (br \ 65536))
                ' shading, as usflag2.bas does: the wave's slope is added to each channel
                r = r + dz
                g = g + dz
                b = b + dz
                If r < 0 Then r = 0
                If r > 255 Then r = 255
                If g < 0 Then g = 0
                If g > 255 Then g = 255
                If b < 0 Then b = 0
                If b > 255 Then b = 255
                buf(n) = RGB(Int(r), Int(g), Int(b))
            End If
        End If
    Next n
    picFlag.Cls
    picFlag.SetPixels buf, pw, ph
    lblStatus.Caption = "Waving flag"
End Sub

' The colour at (u, v) on the flag, before shading: 0 to 1 across and down,
' with v already moved by the wave. r, g and b are set to the shaded colour.
Sub FlagColour(u As Double, v As Double, shade As Double, r As Double, g As Double, b As Double)
    Dim stripe As Long, cr As Double, cg As Double, cb As Double
    stripe = Int(v * 13)
    If stripe < 0 Then stripe = 0
    If stripe > 12 Then stripe = 12
    If stripe Mod 2 = 0 Then
        cr = 190: cg = 30: cb = 45
    Else
        cr = 245: cg = 245: cb = 245
    End If
    ' the canton: 40 percent wide, seven stripes deep
    If u < 0.4 And v < 7 / 13 Then
        cr = 60: cg = 60: cb = 150
        If StarHere(u, v) Then
            cr = 255: cg = 255: cb = 255
        End If
    End If
    r = cr * shade
    g = cg * shade
    b = cb * shade
    If r > 255 Then r = 255
    If g > 255 Then g = 255
    If b > 255 Then b = 255
End Sub

' Whether (u, v) falls on one of the 50 stars. The stars sit on two offset grids,
' 6 across and 5 down in the upper rows, with a radius small enough to keep them
' separate. A point is a star when it is within the star's radius of its centre.
Function StarHere(u As Double, v As Double) As Boolean
    Dim i As Long, j As Long, cx As Double, cy As Double
    Dim dx As Double, dy As Double
    StarHere = False
    For i = 0 To 8
        For j = 0 To 5
            If i Mod 2 = 0 Then
                cx = (j * 2 + 1) * 0.4 / 12
            Else
                cx = (j * 2 + 2) * 0.4 / 12
            End If
            cy = (i + 0.5) * 7 / 13 / 9
            dx = u - cx
            dy = v - cy
            If Abs(dx) + Abs(dy) < 0.018 Then StarHere = True
        Next j
    Next i
End Function
