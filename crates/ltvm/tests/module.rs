//! What a module tells of itself.

use ltvm::FunctionId;
use ltvm_fixtures::module;

#[test]
fn a_function_tells_every_place_where_it_names_one() {
    let mut draft = module(
        "fn f0 {
        b0(v0):
            v1 = pushcont_short f1
            setglob v1, 1
            callref f2
            calldict f3
            run v0 then f4
        }
        fn f1 {
        b0():
            throw 1
        }
        fn f2 {
        b0():
            return
        }
        fn f3 = method 3 {
        b0():
            return
        }
        fn f4 {
        b0():
            throw 4
        }",
    )
    .into_draft();
    let names = draft.functions[0].names_mut();
    let names: Vec<FunctionId> = names.into_iter().map(|id| *id).collect();
    assert_eq!(names, [1, 2, 3, 4].map(FunctionId));
}
