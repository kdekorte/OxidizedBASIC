' frmLists — the ListBox extras: Sorted, ItemData, TopIndex and Columns.

Dim SortAdds As Long

Sub Form_Load()
    TagRows
    lblListsStatus.Caption = "Try the sorted list, the tag button and the columns"
End Sub

' ---- Sorted --------------------------------------------------------------------

Sub cmdSortAdd_Click()
    Dim fruit As Variant
    fruit = Array("Watermelon", "apricot", "Pineapple", "mango", "Nectarine")
    lstSorted.AddItem fruit(SortAdds Mod 5)
    SortAdds = SortAdds + 1
    lblListsStatus.Caption = Plural(lstSorted.ListCount, "fruit") & ", from " & lstSorted.List(0) & " to " & lstSorted.List(lstSorted.ListCount - 1)
End Sub

' Turning Sorted off at run time stops the ordering; turning it back on
' sorts what is there, the rows moving with their places.
Sub cmdSortFlip_Click()
    lstSorted.Sorted = Not lstSorted.Sorted
    If lstSorted.Sorted Then
        lblListsStatus.Caption = "Sorted on: rows land in order again"
    Else
        lblListsStatus.Caption = "Sorted off: AddItem appends to the end"
    End If
End Sub

Sub lstSorted_Click()
    lblListsStatus.Caption = "You picked " & lstSorted.Text
End Sub

' ---- ItemData ------------------------------------------------------------------

' A Long beside each row: its price, here ten times its position.
Sub TagRows()
    Dim i As Integer
    For i = 0 To lstData.ListCount - 1
        lstData.ItemData(i) = (i + 1) * 10
    Next
End Sub

Sub cmdTagRows_Click()
    TagRows
    lblListsStatus.Caption = "Every row tagged with ItemData"
End Sub

Sub lstData_Click()
    lblListsStatus.Caption = lstData.Text & " costs " & lstData.ItemData(lstData.ListIndex)
End Sub

' ---- TopIndex and Columns --------------------------------------------------------

Sub cmdScroll_Click()
    If lstCols.TopIndex + 3 < lstCols.ListCount Then
        lstCols.TopIndex = lstCols.TopIndex + 3
    Else
        lstCols.TopIndex = 0
    End If
    lblListsStatus.Caption = "The columns list shows from row " & lstCols.TopIndex
End Sub
