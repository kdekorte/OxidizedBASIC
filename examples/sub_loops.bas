' sub_loops.bas: Sub calls inside loops, with local and global variables.
'
' Each Sub is called from a loop. The output must be the same with the JIT on
' and off (crates/oxbasic_runtime/tests/jit_examples.rs checks this). Today
' these loops stay interpreted, because compiled loops do not call Subs yet, so
' the test also checks that no loop compiled. When Sub calls are compiled, the
' same test checks the compiled path against this output.
'
' What it covers:
'   - a Sub that updates a global the loop also reads
'   - a Sub that uses its own parameters and locals only
'   - a Sub with a local that has the same name as a global (the local wins)
'   - a Sub that calls another Sub, which writes a global
'   - a Sub called with a parameter, and one called with no parameters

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
For i = 1 To 3000
  AddTo i
  If i Mod 2 = 0 Then AddTwice 1
Next i
Print "total after AddTo loop: "; total

For i = 1 To 3000
  Square i
Next i
Print "trail after Square loop: "; trail

For i = 1 To 3000
  ShadowTotal i
Next i
Print "hits after ShadowTotal loop: "; hits
Print "total is still: "; total

For i = 1 To 3000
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