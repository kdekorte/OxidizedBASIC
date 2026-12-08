' A native shared library on macOS: examples/foreign/libmathlib.dylib (built from mathlib.c).
' Build it with: clang -dynamiclib -o libmathlib.dylib mathlib.c
Declare Function Add (ByVal a As Long, ByVal b As Long) As Long Lib "examples/foreign/libmathlib.dylib" Alias "bas_add"
Declare Function Scale (ByVal x As Double, ByVal factor As Double) As Double Lib "examples/foreign/libmathlib.dylib" Alias "bas_scale"
Declare Function Slen (ByVal s As String) As Long Lib "examples/foreign/libmathlib.dylib" Alias "bas_len"
Declare Function Upper (ByRef s As String) As Long Lib "examples/foreign/libmathlib.dylib" Alias "bas_upper"

Dim t As String
Print Add(2, 40)
Print Scale(1.5, 4)
Print Slen("hello")
t = "abc def"
Upper t
Print t
