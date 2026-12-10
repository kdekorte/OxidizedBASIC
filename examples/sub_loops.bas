' sub_loops.bas: Sub calls inside loops, with local and global variables.
'
' Each Sub is called from a loop. The output must be the same with the JIT on
' and off (crates/oxbasic_runtime/tests/jit_loops.rs checks this). Eligible
' numeric prefixes before top-level procedure calls are compiled and resumed.
' Eligible scalar-Long Subs and Long-returning Functions compile their numeric
' bodies; Subs with local Dim, nested calls, or unsupported statements fall back.
'
' What it covers:
'   - a Sub that updates a global the loop also reads
'   - a Sub that uses its own parameters and locals only
'   - a Sub with a local that has the same name as a global (the local wins)
'   - a Sub that calls another Sub, which writes a global
'   - a Sub called with a parameter, and one called with no parameters
'   - a Function that reads a global
'   - a Function that writes a global
'   - a Function that calls a Sub, which writes a global

Option Explicit

Dim total As Long
Dim hits As Long
Dim trail As Long
Dim i As Long

' updates the global total from a parameter
Sub AddTo(x As Long)
  total = total + x
End Sub

' uses only its own parameter and local: no global changes
Sub Square(x As Long)
  Dim sq As Long
  sq = x * x
  trail = trail + sq Mod 7
End Sub

' a local called total hides the global total: the global is not changed
Sub ShadowTotal(x As Long)
  Dim total As Long
  total = x * 10
  hits = hits + total Mod 3
End Sub

' calls AddTo, so it changes the global total through another Sub
Sub AddTwice(x As Long)
  AddTo x
  AddTo x
End Sub

' takes no parameters and counts the calls in a global
Sub Count()
  hits = hits + 1
End Sub

' --- the loops ---
For i = 1 To 40000
  AddTo i
  If i Mod 2 = 0 Then AddTwice 1
Next i
Print "total after AddTo loop: "; total

For i = 1 To 46000
  Square i
Next i
Print "trail after Square loop: "; trail

For i = 1 To 100000
  ShadowTotal i
Next i
Print "hits after ShadowTotal loop: "; hits
Print "total is still: "; total

For i = 1 To 40000
  Count
  total = total + 1
Next i
Print "hits after Count loop: "; hits
Print "total after Count loop: "; total

' a loop that reads the global the Sub writes, and checks it every pass
Dim running As Long
running = 0
For i = 1 To 500
  AddTo 2
  running = running + total Mod 5
Next i
Print "running: "; running
Print "final total: "; total

' --- Functions: reads a global, writes a global, and calls a Sub ---

' reads the global scale: the result depends on the current value of total
Function Scaled(x As Long) As Long
  Scaled = x * 2 + total Mod 3
End Function

' writes the global hits, and returns a value from its parameter
Function Tally(x As Long) As Long
  hits = hits + 1
  Tally = x Mod 4
End Function

' calls AddTo, so it changes the global total through a Sub
Function Bump(x As Long) As Long
  AddTo x
  Bump = x + 1
End Function

Dim f As Long
Dim fsum As Long
fsum = 0
For i = 1 To 40000
  f = Scaled(i)
  fsum = fsum + f
Next i
Print "Scaled sum: "; fsum

Dim tsum As Long
tsum = 0
For i = 1 To 100000
  tsum = tsum + Tally(i)
Next i
Print "Tally sum: "; tsum
Print "hits after Tally loop: "; hits

Dim bsum As Long
bsum = 0
For i = 1 To 40000
  bsum = bsum + Bump(1)
Next i
Print "Bump sum: "; bsum
Print "total after Bump loop: "; total