//! Which names a procedure may write, including through the procedures it
//! calls. A compiled loop that calls a `Sub` must know which of its own
//! variables that `Sub` can change, so it can read them from memory again after
//! the call. This is analysis only: it generates no code.

use crate::jit::Used;
use oxbasic_ast::{ProcDecl, Stmt};
use std::collections::{HashMap, HashSet};

/// For each procedure (by lower-case name), the names it may write that are not
/// its own parameters or locals: the globals it can change, directly or by
/// calling another procedure. Calls to procedures not in `decls` (built-ins)
/// write nothing.
///
/// A procedure that calls itself, directly or through others, is handled by
/// iterating to a fixed point, so the analysis always terminates.
#[cfg(test)]
pub fn may_write_globals(decls: &[ProcDecl]) -> HashMap<String, HashSet<String>> {
    // each procedure's names: its parameters, its own name and its locals. A
    // name a procedure owns is its own variable, so a write of it reaching the
    // procedure from a callee is not a write of a global
    let mut owned: HashMap<String, HashSet<String>> = HashMap::new();
    // the direct writes of each procedure, and what it calls
    let mut direct: HashMap<String, (HashSet<String>, Vec<String>)> = HashMap::new();
    for d in decls {
        let name = d.name.to_lowercase();
        let u = Used::of(&d.body);
        let mut own: HashSet<String> = d.params.iter().map(|p| p.name.to_lowercase()).collect();
        own.insert(name.clone());
        own.extend(local_names(&d.body));
        let writes: HashSet<String> = u
            .writes
            .iter()
            .chain(&u.fors)
            .filter(|n| !own.contains(*n))
            .cloned()
            .collect();
        direct.insert(name.clone(), (writes, u.calls.clone()));
        owned.insert(name, own);
    }

    let mut result: HashMap<String, HashSet<String>> = direct
        .iter()
        .map(|(k, (w, _))| (k.clone(), w.clone()))
        .collect();

    // propagate writes through calls until nothing changes
    loop {
        let mut changed = false;
        for (name, (_, calls)) in &direct {
            let mut add: Vec<String> = Vec::new();
            for callee in calls {
                if let Some(cw) = result.get(callee) {
                    add.extend(cw.iter().cloned());
                }
            }
            let own = &owned[name];
            let entry = result.get_mut(name).expect("every procedure has an entry");
            for n in add {
                // a callee's write of a name this procedure owns is its own variable,
                // not the global; any other write is a global write of this one
                if !own.contains(&n) && entry.insert(n) {
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    result
}

/// For each procedure (by lower-case name), every name it reads or writes that is
/// not its own parameter or local, including through the procedures it calls at
/// any depth. A compiled Function binds each of these to the caller loop's
/// register, so a global reached only through a callee is still shared.
/// Propagated to a fixed point, so recursion terminates.
pub fn may_touch_globals(decls: &[std::rc::Rc<ProcDecl>]) -> HashMap<String, HashSet<String>> {
    let mut owned: HashMap<String, HashSet<String>> = HashMap::new();
    let mut direct: HashMap<String, (HashSet<String>, Vec<String>)> = HashMap::new();
    for d in decls {
        let name = d.name.to_lowercase();
        let u = Used::of(&d.body);
        let mut own: HashSet<String> = d.params.iter().map(|p| p.name.to_lowercase()).collect();
        own.insert(name.clone());
        own.extend(local_names(&d.body));
        let touched: HashSet<String> = u
            .reads
            .iter()
            .chain(&u.writes)
            .chain(&u.fors)
            .filter(|n| !own.contains(*n))
            .cloned()
            .collect();
        direct.insert(name.clone(), (touched, u.calls.clone()));
        owned.insert(name, own);
    }

    let mut result: HashMap<String, HashSet<String>> = direct
        .iter()
        .map(|(k, (t, _))| (k.clone(), t.clone()))
        .collect();

    loop {
        let mut changed = false;
        for (name, (_, calls)) in &direct {
            let mut add: Vec<String> = Vec::new();
            for callee in calls {
                if let Some(ct) = result.get(callee) {
                    add.extend(ct.iter().cloned());
                }
            }
            let own = &owned[name];
            let entry = result.get_mut(name).expect("every procedure has an entry");
            for n in add {
                if !own.contains(&n) && entry.insert(n) {
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    result
}

/// The `Dim`ed names of a body (its locals), lower case.
fn local_names(body: &[Stmt]) -> Vec<String> {
    let mut out = Vec::new();
    for s in body {
        if let Stmt::Dim(decls) = s {
            for d in decls {
                out.push(d.name.to_lowercase());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The procedure declarations of `src`, as the interpreter receives them.
    fn program_decls(src: &str) -> Vec<ProcDecl> {
        let prog = oxbasic_parser::parse(src).expect("parses");
        prog.items
            .into_iter()
            .filter_map(|item| match item {
                oxbasic_ast::Item::Proc(p) => Some(p),
                _ => None,
            })
            .collect()
    }

    fn writes_of(src: &str, proc_name: &str) -> Vec<String> {
        let decls = program_decls(src);
        let map = may_write_globals(&decls);
        let mut v: Vec<String> = map[&proc_name.to_lowercase()].iter().cloned().collect();
        v.sort();
        v
    }

    #[test]
    fn a_sub_that_writes_a_global_reports_it() {
        let src = "Dim total As Long\nSub AddIt(x As Long)\n  total = total + x\nEnd Sub\n";
        assert_eq!(writes_of(src, "AddIt"), ["total"]);
    }

    #[test]
    fn its_own_parameters_and_locals_are_not_globals() {
        let src = "Sub Work(x As Long)\n  Dim n As Long\n  n = x\n  x = 2\nEnd Sub\n";
        assert!(writes_of(src, "Work").is_empty());
    }

    #[test]
    fn a_write_through_a_called_sub_is_a_write_of_the_caller() {
        let src = "Dim total As Long\nSub Inner()\n  total = total + 1\nEnd Sub\nSub Outer()\n  Inner\nEnd Sub\n";
        assert_eq!(writes_of(src, "Outer"), ["total"]);
    }

    #[test]
    fn recursion_terminates_and_still_reports_the_write() {
        let src = "Dim total As Long\nSub Loopy(n As Long)\n  total = total + n\n  If n > 0 Then Loopy n - 1\nEnd Sub\n";
        assert_eq!(writes_of(src, "Loopy"), ["total"]);
    }

    #[test]
    fn a_callers_own_local_hides_the_global_it_shadows() {
        let src = "Dim total As Long\nSub Inner()\n  total = total + 1\nEnd Sub\nSub Outer()\n  Dim total As Long\n  Inner\nEnd Sub\n";
        assert!(
            writes_of(src, "Outer").is_empty(),
            "{:?}",
            writes_of(src, "Outer")
        );
    }

    #[test]
    fn a_read_only_sub_writes_nothing() {
        let src = "Dim total As Long\nSub Show(x As Long)\n  Print x + total\nEnd Sub\n";
        assert!(writes_of(src, "Show").is_empty());
    }

    #[test]
    fn a_function_reaches_a_global_through_the_sub_it_calls() {
        let src = "Dim total As Long\nSub AddIt(x As Long)\n  total = total + x\nEnd Sub\nFunction Twice(x As Long) As Long\n  AddIt x\n  Twice = x * 2\nEnd Function\n";
        let decls: Vec<std::rc::Rc<ProcDecl>> = program_decls(src)
            .into_iter()
            .map(std::rc::Rc::new)
            .collect();
        let map = may_touch_globals(&decls);
        assert!(
            map["twice"].contains("total"),
            "Twice reaches total through AddIt"
        );
    }

    #[test]
    fn a_callers_own_local_is_not_reached_through_a_callee() {
        let src = "Sub AddIt(x As Long)\n  total = total + x\nEnd Sub\nSub Work()\n  Dim total As Long\n  AddIt 1\nEnd Sub\n";
        let decls: Vec<std::rc::Rc<ProcDecl>> = program_decls(src)
            .into_iter()
            .map(std::rc::Rc::new)
            .collect();
        let map = may_touch_globals(&decls);
        assert!(
            !map["work"].contains("total"),
            "Work's own total is not a global"
        );
    }
}
