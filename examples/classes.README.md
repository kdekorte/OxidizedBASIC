# Classes and properties example

`classes.bas` is a console program that shows the class-module features:
`Class … End Class`, fields, `Sub` and `Function` methods, `Property Get`,
`Property Let` and `Property Set`, `New`, `Set`, `Me`, and `Class_Initialize`.

Run it from the repository root:

```
oxbasic run examples/classes.bas
```

## What it shows

| Feature | Where in `classes.bas` |
|---|---|
| A class with private fields | `Account`: `balance`, `owner` |
| `Property Get` / `Property Let` | `Owner`, read and written as `alice.Owner` |
| A read-only property | `Balance`: only a `Property Get`, so no assignment |
| A `Sub` and a `Function` method | `Deposit`, `Withdraw` |
| `Me` inside a method | `Describe` prints `Me.Owner` and `Me.Balance` |
| Instances keep their own fields | `alice` and `bob` |
| `Set` copies a reference | `Set alias = alice`; `alias = alice` compares True |
| A property that holds an object | `Holder.Current`, a `Property Set` taking an `Account` |
| `Class_Initialize` | `Counter` starts at 100 when `New` creates it |

## Expected output

```
Alice has  50
withdrew 20
refused: not enough money
balance:  30
Alice has  30
Bob has  7
through alias:  31
same object: True
different object: False
held by holder:  10
after Class_Initialize:  100
after an update:  101
plain assignment error:  13
```

## Rules to notice

- A class variable holds a reference, so it is set with `Set`. A plain `=` on
  it is error 13.
- A class member is an instance member: each `New` gets its own fields.
- Properties are called like fields, but a `Property Get` with no `Let` or
  `Set` cannot be assigned.
- Errors can be trapped with `On Error Resume Next`, and `Err.Number` read
  afterwards, as in VB.