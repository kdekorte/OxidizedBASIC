# DataGrid scrollbar diagnostic

This network-free project intentionally makes both DataGrid scrollbars necessary.
It prints the view received by the BASIC runtime whenever `Grid1_Scroll` runs.

```sh
OXB_GRID_TRACE=1 ./target/debug/oxbasic play examples/gridscroll/gridscroll.oxproj
```

After `GRID READY` appears in the terminal:

1. Click the empty part of the **vertical** track below its thumb.
2. Click the empty part of the **horizontal** track right of its thumb.
3. Drag each grey thumb toward the far end, releasing after each drag.

Please return all terminal lines beginning with either `GRID` or `[oxbasic:grid]`,
and say which of those interactions visibly moved the grid or its thumb.