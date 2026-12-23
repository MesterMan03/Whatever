# Core

Core is the game developer's main mod. New projects add their entry script, initial scene and editable assets here. Additional mods are optional extensions.

In `mod.toml`, `[mod]` defines the game’s name and release version. Keep its ID set to `core`. The `[game]` section sets the stable game ID, tick rate and default runtime mode. The editor's starter meshes, shaders and font live in its separate `resources/starter` library and are imported into the scene-owning mod only when used. Assets are ordinary VFS files and can be changed or deleted.

The source checkout's `games/test/mods/debug` contains optional diagnostic tools and demonstrations. New games do not include them.
