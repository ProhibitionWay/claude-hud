//! The `code` tool on a small Unreal project and a small engine made here.

use claude_media::{Code, serve};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn put(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn ask(code: &mut Code, args: Value) -> String {
    code.call(&args).unwrap()["content"][0]["text"].as_str().unwrap().to_owned()
}

fn make(root: &Path) -> Code {
    put(root, "engine/Engine/Build/Build.version", "{}");
    put(
        root,
        "engine/Engine/Source/Runtime/Core/Public/Actor.h",
        "
/** Something in the world. */
UCLASS()
class ENGINE_API AActor : public UObject
{
public:
    /** Moves it. */
    UFUNCTION(BlueprintCallable)
    void MoveTo(FVector Where);
    template <class T> T* Get() const
    {
        return Cast<T>(Thing);
    }
};
",
    );
    put(
        root,
        "engine/Engine/Source/Runtime/Core/Private/Actor.cpp",
        "void AActor::MoveTo(FVector Where)\n{\n    Place = Where;\n}\n",
    );
    let core = "engine/Engine/Source/Runtime/Core/Public";
    put(root, &format!("{core}/Android/Env.h"), "namespace J { struct TArray { int A; }; }");
    put(root, &format!("{core}/Array.h"), "template <class T> class TArray { void Add(T X); };");
    put(
        root,
        &format!("{core}/UnrealString.h.inl"),
        "class UE_STRING_CLASS { static UE_STRING_CLASS Printf(int X); };",
    );
    put(
        root,
        &format!("{core}/Vector.h"),
        "namespace UE::Math { template <class T> struct TVector { T Dist() const; }; }",
    );
    put(root, "game/Game/Test.uproject", "{\"EngineAssociation\": \"none such\"}");
    put(
        root,
        "game/Game/Source/Test/Shelf.h",
        "
UCLASS()
class AShelf : public AActor
{
    GENERATED_BODY()
public:
    // Puts one in.
    UFUNCTION()
    int32 AddBook(int32 Id);
    int32 Count() const
    {
        return Books.Num();
    }
    TArray<int32> Books;
};
",
    );
    put(
        root,
        "game/Game/Source/Test/Shelf.cpp",
        "#include \"Shelf.h\"\r\n\r\nint32 AShelf::AddBook(int32 Id)\r\n{\r\n    // AddBook\r\n    return Books.Add(Id);\r\n}\r\n\r\nvoid Fill(AShelf& S)\r\n{\r\n    S.AddBook(1);\r\n}\r\n",
    );
    put(root, "game/Game/Intermediate/Source/Old.cpp", "void Old() {}");
    Code::with(&root.join("game/Game"), Some(root.join("engine")), &root.join("keep"))
}

#[test]
fn definitions_declarations_and_uses() {
    let dir = tempfile::tempdir().unwrap();
    let mut code = make(dir.path());
    let add = ask(&mut code, json!({"names": ["AShelf::AddBook"]}));
    assert_eq!(
        add,
        "== Source/Test/Shelf.cpp:3\nint32 AShelf::AddBook(int32 Id)\n{\n    // AddBook\n    return Books.Add(Id);\n}\n\n\
        == Source/Test/Shelf.h:7\n// Puts one in.\nUFUNCTION()\nint32 AddBook(int32 Id);"
    );
    let class = ask(&mut code, json!({"names": ["AShelf"]}));
    assert!(class.contains("int32 Count() const {...}\n    TArray<int32> Books;\n};"), "{class}");
    let uses = ask(&mut code, json!({"names": ["AddBook"], "uses": true}));
    assert_eq!(uses, "== 1 uses of AddBook\nSource/Test/Shelf.cpp\n  11 Fill: S.AddBook(1);");
    assert!(ask(&mut code, json!({"names": ["Shelf.cpp:11"]})).contains("void Fill(AShelf& S)"));
    assert_eq!(ask(&mut code, json!({"names": ["Shelf.cpp:3-3", "Shelf.cpp:4-5"]})).matches("==").count(), 2);
    assert_eq!(
        ask(&mut code, json!({"names": ["Shelf.cpp"]})),
        "== Source/Test/Shelf.cpp, 12 lines\n3 int32 AShelf::AddBook(int32 Id)\n9 void Fill(AShelf& S)"
    );
    assert!(ask(&mut code, json!({"names": ["AShelf::*book*"]})).lines().count() == 3);
    assert!(ask(&mut code, json!({"names": ["Old", "Shelf.cpp:99"]})).starts_with("Old: not found"));
    assert!(code.call(&json!({"names": []})).is_err() && code.call(&json!({})).is_err());
}

#[test]
fn the_engine_and_what_a_class_inherits() {
    let dir = tempfile::tempdir().unwrap();
    let mut code = make(dir.path());
    let class = ask(&mut code, json!({"names": ["AActor"]}));
    assert!(
        class.starts_with("== Engine/Source/Runtime/Core/Public/Actor.h:2\n/** Something in the world. */"),
        "{class}"
    );
    let own = ask(&mut code, json!({"names": ["AShelf::MoveTo"]}));
    assert!(own.starts_with("AShelf::MoveTo comes from AActor:") && own.contains("/** Moves it. */"), "{own}");
    assert!(!own.contains("Place = Where"));
    assert!(ask(&mut code, json!({"names": ["AActor::Get"]})).ends_with("T* Get() const {...}"));
    assert!(ask(&mut code, json!({"names": ["AActor::Get"], "body": true})).contains("Cast<T>(Thing)"));
    assert!(ask(&mut code, json!({"names": ["AActor::MoveTo"], "body": true})).contains("Place = Where"));
    let array = ask(&mut code, json!({"names": ["TArray"]}));
    assert!(array.contains("Public/Array.h") && !array.contains("Android"), "{array}");
    assert!(ask(&mut code, json!({"names": ["FString::Printf"]})).contains("static FString Printf(int X);"));
    assert!(ask(&mut code, json!({"names": ["FVector::Dist"]})).contains("T Dist() const;"));
    assert_eq!(fs::read_dir(dir.path().join("keep")).unwrap().count(), 1);
}

#[test]
fn nothing_twice_unless_it_changed() {
    let dir = tempfile::tempdir().unwrap();
    let mut code = make(dir.path());
    let long = |x: &str| format!("void Long()\n{{\n{}}}\n", format!("    Call({x});\n").repeat(60));
    put(dir.path(), "game/Game/Source/Test/Long.cpp", &long("1"));
    let args = || json!({"names": ["Long"]});
    assert!(ask(&mut code, args()).contains("Call(1)"));
    assert!(ask(&mut code, args()).contains("shown before, unchanged"));
    assert!(ask(&mut code, json!({"names": ["Long"], "again": true})).contains("Call(1)"));
    put(dir.path(), "game/Game/Source/Test/Long.cpp", &long("22"));
    assert!(ask(&mut code, args()).contains("Call(22)"));
}

#[test]
fn only_unreal_projects_have_the_tool() {
    let dir = tempfile::tempdir().unwrap();
    make(dir.path());
    let keep = dir.path().join("keep");
    assert!(Code::open(&dir.path().join("engine"), &keep).is_none());
    let listed = |code| {
        let mut out = Vec::new();
        let ask = json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}).to_string();
        serve(ask.as_bytes(), &mut out, Path::new("unused"), code, None).unwrap();
        String::from_utf8(out).unwrap().contains("\"name\":\"code\"")
    };
    assert!(!listed(None));
    for from in ["game", "game/Game", "game/Game/Source/Test"] {
        assert!(listed(Code::open(&dir.path().join(from), &keep)), "{from}");
    }
    let mut code = Code::open(&dir.path().join("game"), &keep).unwrap();
    assert!(ask(&mut code, json!({"names": ["Fill"]})).starts_with("== Game/Source/Test/Shelf.cpp:9"));
}
