' classes.bas: class modules, properties and object references.
'
' A class is declared with Class ... End Class. Its Dim fields are private to
' each instance, Sub and Function are methods, and Property Get, Property Let
' and Property Set are the accessors that make a member look like a value.
' Objects are created with New and assigned with Set; a class variable is
' never assigned with a plain =.

Option Explicit

Class Account
  Private balance As Long
  Private owner As String

  Public Property Get Owner() As String
    Owner = owner
  End Property

  Public Property Let Owner(name As String)
    owner = name
  End Property

  ' a read-only view: there is no Let or Set, so it cannot be assigned
  Public Property Get Balance() As Long
    Balance = balance
  End Property

  Public Sub Deposit(amount As Long)
    balance = balance + amount
  End Sub

  Public Function Withdraw(amount As Long) As Boolean
    If amount > balance Then
      Withdraw = False
    Else
      balance = balance - amount
      Withdraw = True
    End If
  End Function

  Public Sub Describe()
    ' Me is the instance the method was called on
    Print Me.Owner; " has "; Me.Balance
  End Sub
End Class

Class Holder
  Private account As Account

  ' a Property Set takes an object, and Set assigns it
  Public Property Get Current() As Account
    Set Current = account
  End Property

  Public Property Set Current(ByRef value As Account)
    Set account = value
  End Property
End Class

Class Counter
  Public Count As Long

  ' runs once, when New creates the instance
  Private Sub Class_Initialize()
    Count = 100
  End Sub
End Class

' --- use ---
Dim alice As Account, bob As Account, aliceCopy As Account
Dim holder As Holder, counter As Counter

Set alice = New Account
alice.Owner = "Alice"
alice.Deposit 50
alice.Describe

If alice.Withdraw(20) Then Print "withdrew 20"
If Not alice.Withdraw(500) Then Print "refused: not enough money"
Print "balance: "; alice.Balance

' a second instance keeps its own fields
Set bob = New Account
bob.Owner = "Bob"
bob.Deposit 7
alice.Describe
bob.Describe
' Set copies the reference, not the object: both names are one account
Set aliceCopy = alice
aliceCopy.Deposit 1
Print "through aliceCopy: "; alice.Balance
Print "same object: "; (aliceCopy = alice)
Print "different object: "; (alice = bob)

' a property that holds an object
Set holder = New Holder
Set holder.Current = bob
holder.Current.Deposit 3
Print "held by holder: "; bob.Balance

Set counter = New Counter
Print "after Class_Initialize: "; counter.Count
counter.Count = counter.Count + 1
Print "after an update: "; counter.Count

' a class variable is a reference, so it needs Set: a plain = is error 13
On Error Resume Next
alice = bob
Print "plain assignment error: "; Err.Number
On Error GoTo 0
