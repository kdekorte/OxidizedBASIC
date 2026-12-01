' A deterministic JIT benchmark: the result is the same with JIT on or off.
' It compares a numeric For loop with a For loop that calls a Sub.
' Use the paired release benchmark in crates/oxbasic_runtime/tests/jit_benchmark.rs.
Dim SubTotal As Long
Sub AddToTotal(value As Long)
  SubTotal = SubTotal + value
End Sub

ITERATIONS = 10000000
COUNT = 0
FOR I = 0 TO ITERATIONS - 1
  IF I MOD 2 = 0 THEN COUNT = COUNT + I ELSE COUNT = COUNT - I
NEXT I
PRINT COUNT

' This loop is deliberately outside the JIT subset because it calls a Sub.
SubTotal = 0
FOR I = 1 TO 10000
  AddToTotal I
NEXT I
PRINT SubTotal