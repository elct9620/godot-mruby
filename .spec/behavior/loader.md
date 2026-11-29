# Loader

How a file's constants reach the Ruby that uses them without `require`: a realm's class index names every file after its path, and the loader runs the file that names a constant at the constant's first use.

## Includes

- `rust/src/realm.rs`
- `tasks/support/loader.rb`
- `tasks/support/loader/*.rb`
- `godot/test/unit/loader/**/*_test.rb`
- `rust/src/realm/index.rs`
- `rust/src/game.rs`

## `RL-001` Two files naming one constant are warned about

| Step | Statement |
| --- | --- |
| Given | two files whose paths spell one constant, apart from an underscore |
| When | a realm's class index takes them in |
| Then | the log carries a warning that neither of them loads by name |

## `RL-002` A namespace's own constant is found inside it though an outer one of its name loaded first

| Step | Statement |
| --- | --- |
| Given | a file inside a namespace, whose name a file outside the namespace shares |
| Given | the outer file has loaded |
| When | code inside the namespace uses the name once the namespace exists |
| Then | it gets the namespace's own constant |

## `RL-003` A file naming a constant the realm already has is warned about

| Step | Statement |
| --- | --- |
| Given | a file whose path spells a constant mruby already defines |
| When | a realm's class index takes it in |
| Then | the log carries a warning that it never loads by name |

## `RL-004` A constant a file names loads at its first use

| Step | Statement |
| --- | --- |
| Given | a file under `res://` defining the constant its path spells |
| When | Ruby first uses that constant |
| Then | it gets what the file defined |

## `RL-005` A namespace's own file runs before a file inside it

| Step | Statement |
| --- | --- |
| Given | a file defining a namespace, and a file inside its directory that reopens it to define a class |
| When | Ruby first uses that class |
| Then | the class reaches what the namespace's own file defined |

## `RL-006` A directory with no file of its own is an empty module

| Step | Statement |
| --- | --- |
| Given | a directory holding a file but no file of the directory's own name |
| When | Ruby first uses the constant the directory spells |
| Then | it gets a module holding the constants of the files inside it |

## `RL-007` A directory's module answers only to the name Zeitwerk gives it

| Step | Statement |
| --- | --- |
| Given | a directory with no file of its own name, whose name Zeitwerk camelizes one way |
| When | Ruby uses the constant spelled another way |
| Then | it raises `NameError` naming the spelling the directory has |

## `RL-008` A name used inside a namespace finds that namespace's file first

| Step | Statement |
| --- | --- |
| Given | a file inside a namespace's directory, and code inside that namespace using its name alone |
| When | the code runs |
| Then | it gets the constant of the file inside the namespace |

## `RL-009` A name no file spells raises the NameError core Ruby raises

| Step | Statement |
| --- | --- |
| Given | a constant no file under `res://` spells |
| When | Ruby uses it |
| Then | it raises `NameError` with core Ruby's message, naming the constant |

## `RL-010` A qualified name its namespace lacks is looked for outward

| Step | Statement |
| --- | --- |
| Given | a file in a namespace's directory, and a namespace inside it whose directory has no file of that name |
| When | Ruby uses the name qualified by the inner namespace |
| Then | it gets the constant of the file in the outer namespace |

## `RL-011` A node script's namespace file runs before it

| Step | Statement |
| --- | --- |
| Given | a node script inside a namespace's directory that reopens the namespace, and the namespace's own file |
| When | a method of a node with that script is called |
| Then | the script reaches what the namespace's own file defined |

## `RL-012` A file under a test directory loads by name

| Step | Statement |
| --- | --- |
| Given | a file under a test directory that is not a test file |
| When | a test uses the constant its path spells from the test directory |
| Then | it gets what the file defined |

## `RL-013` A test class loaded by name during a run does not run

| Step | Statement |
| --- | --- |
| Given | a file defining a test class, which a test loads by name |
| When | the run goes on |
| Then | the loaded class's tests do not run |

## `RL-014` A constant two files spell does not load by name

| Step | Statement |
| --- | --- |
| Given | two files whose paths spell one constant, apart from an underscore |
| When | Ruby uses that constant |
| Then | it raises `NameError` |

## `RL-015` A constant needed while its own file runs raises NameError naming the cycle

| Step | Statement |
| --- | --- |
| Given | two files, each needing the other's constant before defining its own |
| When | Ruby first uses one of the constants |
| Then | it raises `NameError` naming the files in the order they needed each other |

## `RL-016` A file that runs without defining its constant raises NameError

| Step | Statement |
| --- | --- |
| Given | a file that runs cleanly but defines something other than the constant its path spells |
| When | Ruby first uses that constant |
| Then | it raises `NameError` naming the file that did not define it |

## `RL-017` A file that raises takes the constants it created with it

| Step | Statement |
| --- | --- |
| Given | a file that defines its constant and another beside it, then raises |
| When | Ruby uses its constant and the exception is rescued |
| Then | neither constant is defined |

## `RL-018` A file loaded while a failing file ran keeps its constants

| Step | Statement |
| --- | --- |
| Given | a file that loads another file by name, which runs cleanly, and then raises |
| When | Ruby uses the failing file's constant and the exception is rescued |
| Then | the constant of the file it loaded is still defined |

## `RL-019` A file that raised runs again at the next use of its constant

| Step | Statement |
| --- | --- |
| Given | a file that raised the first time its constant was used |
| When | Ruby uses the constant again |
| Then | the file runs again and raises what it raised before |

## `RL-020` A file loaded by name that does not parse raises SyntaxError at its line

| Step | Statement |
| --- | --- |
| Given | a file whose source does not parse |
| When | Ruby first uses the constant its path spells |
| Then | it raises `SyntaxError` naming the file and the line |

## `RL-021` An exception in a file loaded by name is reported at that file's line

| Step | Statement |
| --- | --- |
| Given | a test using a constant whose file raises |
| When | the runner scene runs headless on that directory |
| Then | the log carries the test's error at the line of the file that raised |

## `RL-022` A directory's module made while a failing file ran stays

| Step | Statement |
| --- | --- |
| Given | a file that uses a class inside a directory with no file of its own name, then raises |
| When | Ruby uses the failing file's constant and the exception is rescued |
| Then | the directory's module is still defined |

## `RL-023` The hook that tells the loader of new constants stays private

| Step | Statement |
| --- | --- |
| Given | a realm whose loader learns of each constant a running file creates |
| When | Ruby calls `const_added` on a module from outside it |
| Then | it raises `NoMethodError`, as core Ruby's private hook does |

## `RL-024` A file naming a constant a realm opens with is warned about

| Step | Statement |
| --- | --- |
| Given | a file whose path spells a constant an extension defines as the realm opens |
| When | a realm's class index takes it in |
| Then | the log carries a warning that it never loads by name |

## `RL-025` A file naming a constant an extension installed later defines is warned about

| Step | Statement |
| --- | --- |
| Given | a realm whose class index took in a file whose path spells a constant an extension defines |
| When | the extension is installed into the realm |
| Then | the log carries a warning that the file never loads by name |

## `RL-026` A file that opens another file's class runs after that file

| Step | Statement |
| --- | --- |
| Given | a file whose `class` statement opens a class another file's path names, which has not loaded |
| When | Ruby first uses the constant of the opening file |
| Then | the class has what both files define |

## `RL-027` Opening another file's class with another superclass raises TypeError

| Step | Statement |
| --- | --- |
| Given | a file whose `class` statement opens a class another file's path names, writing a superclass that file does not |
| When | Ruby first uses the constant of the opening file |
| Then | it raises `TypeError` for the superclass mismatch |

## `RL-028` A directory's module a file opens is made before the file runs

| Step | Statement |
| --- | --- |
| Given | a file outside a directory with no file of its own name, whose `module` statement opens the directory's module, then raises |
| When | Ruby uses the failing file's constant and the exception is rescued |
| Then | the directory's module is still defined |

## `RL-029` A node script whose class extends another class than its ancestry says raises TypeError

| Step | Statement |
| --- | --- |
| Given | a node script whose superclass, as Ruby looks it up, is not the class its ancestry found by the loader's rule |
| When | Ruby first uses the node script's constant |
| Then | it raises `TypeError` naming the file its ancestry found |

## `RL-030` A library file's superclass is Ruby's to look up

| Step | Statement |
| --- | --- |
| Given | a library file whose superclass, as Ruby looks it up, is not the class the loader's rule would find |
| When | Ruby first uses the library file's constant |
| Then | its class extends the class Ruby found |

## `RL-031` A file under a root directory names its constant from the top level

| Step | Statement |
| --- | --- |
| Given | a file under one of the project's root directories |
| When | Ruby uses the constant its path spells from that root directory |
| Then | it gets what the file defined, and the root directory is no namespace |

## `RL-032` One namespace spans the directories that spell it under different root directories

| Step | Statement |
| --- | --- |
| Given | two directories spelling the same namespace, each under another root directory |
| When | Ruby uses a constant from each of them inside that namespace |
| Then | both load, and the namespace is one module

## `RL-033` A namespace's own constant is found inside it though an outer one of its name loads later

| Step | Statement |
| --- | --- |
| Given | a file inside a namespace, whose name a file outside the namespace shares |
| Given | the namespace exists |
| When | the outer file loads, then code inside the namespace uses the name |
| Then | it gets the namespace's own constant |

## `RL-034` An outer constant loads though the namespace's own file of its name raises

| Step | Statement |
| --- | --- |
| Given | an existing namespace whose file raises, whose name a file outside the namespace shares |
| When | the outer file loads |
| Then | the outer constant is defined, and the namespace has none of that name |

## `RL-035` A namespace's own file that raises as an outer constant loads is reported at its file

| Step | Statement |
| --- | --- |
| Given | an existing namespace whose file raises, whose name a file outside the namespace shares |
| When | the outer file loads |
| Then | the log carries the namespace's file's exception at its line |

## `RL-036` The class index names no file under the project's template directory

| Step | Statement |
| --- | --- |
| Given | a `.rb` file under the directory the editor reads the project's script templates from |
| When | Ruby uses the constant its path would spell |
| Then | it raises `NameError`, since a template is no file of the game |

## `RL-037` Reaching a file by name reads that file alone

| Step | Statement |
| --- | --- |
| Given | a project of library files spread over directories, and one twenty times its size |
| When | Ruby reaches each file's constant by name in each project |
| Then | each project's files are listed as many times as the other's, and each file's source and declarations are read as many times |

## `RL-038` A node script's ancestry reads its own lineage alone

| Attribute | Value |
| --- | --- |
| relates | `RL-037` |

| Step | Statement |
| --- | --- |
| Given | a project of node scripts extending one base, as the game's files are listed, and one twenty times its size |
| When | each node script's ancestry is read in each project, as a node is given the script |
| Then | each project's files are listed as many times as the other's, each script's lineage is read as many times, and one class index answers every script |

## `RL-039` A file added since the realm opened loads by name once the realm takes the project's files in

| Step | Statement |
| --- | --- |
| Given | a realm that opened before a file was added to the project |
| Given | the realm took in the project's files since |
| When | Ruby first uses the constant the added file's path spells |
| Then | it gets what the file defined |

## `RL-040` Taking in the files a realm already holds warns of nothing again

| Attribute | Value |
| --- | --- |
| relates | `RL-001` |

| Step | Statement |
| --- | --- |
| Given | a realm whose class index took in two files naming one constant, which it warned about |
| When | the realm takes in the same files again |
| Then | the log carries no new warning |

## `RL-041` A file a listing of the project finds arrives once

| Attribute | Value |
| --- | --- |
| refines | `RL-039` |

| Step | Statement |
| --- | --- |
| Given | a listing of the project's files, and a file added to the project since |
| Given | the project was listed again twice |
| When | the files that arrived since are taken |
| Then | they are the added file alone |

## `RL-042` A file the editor asked about arrives once

| Attribute | Value |
| --- | --- |
| refines | `RL-039` |

| Step | Statement |
| --- | --- |
| Given | a listing of the project's files, and a file added to the project since |
| Given | the editor asked about the added file, then the project was listed again |
| When | the files that arrived since are taken |
| Then | they are the added file alone |

## `RL-043` A file opening inside its own class a constant another file names runs after that file

| Attribute | Value |
| --- | --- |
| relates | `RL-026` |

| Step | Statement |
| --- | --- |
| Given | a file whose `class` statement, inside the file's own class, opens a class another file's path names |
| When | Ruby first uses the constant of the opening file |
| Then | the inner class has what both files define |

## `RL-044` A file whose own class needs a file that raises takes its class with it

| Attribute | Value |
| --- | --- |
| relates | `RL-017` |

| Step | Statement |
| --- | --- |
| Given | a file opening inside its own class a constant whose own file raises |
| When | Ruby first uses the constant of the opening file and the exception is rescued |
| Then | the opening file's constant is not defined |
