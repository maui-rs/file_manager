// The NDK transfers C++ arrays to the caller. Keep allocation semantics on this side of the ABI.
#include <cstddef>
#include <cstdint>
#include <dlfcn.h>
#if __has_include(<filemanagement/clouddiskmanager/oh_cloud_disk_manager.h>)
#include <filemanagement/clouddiskmanager/oh_cloud_disk_manager.h>
#endif

using Visitor = void(*)(void*, const char*, size_t, const char*, size_t, uint32_t, bool);
extern "C" int maui_file_manager_cloud(int operation, char* path, size_t length, char* alias,
                                        size_t aliasLength, uint32_t name, bool active,
                                        Visitor emit, void *context) {
#if __has_include(<filemanagement/clouddiskmanager/oh_cloud_disk_manager.h>)
    static void *library = dlopen("libohclouddiskmanager.so", RTLD_LOCAL | RTLD_NOW);
    if (!library) return 801;
    if (operation == 5) {
        const char *required[] = {
            "OH_CloudDisk_GetSyncFolders", "OH_CloudDisk_RegisterSyncFolder",
            "OH_CloudDisk_UpdateCustomAlias", "OH_CloudDisk_UnregisterSyncFolder",
            "OH_CloudDisk_ActiveSyncFolder", "OH_CloudDisk_DeactiveSyncFolder"
        };
        for (auto name : required) if (!dlsym(library, name)) return 801;
        return 0;
    }
    CloudDisk_SyncFolderPath location{path, length};
    using Update = CloudDisk_ErrorCode(*)(CloudDisk_SyncFolderPath);
    if (operation == 0) {
        using List = CloudDisk_ErrorCode(*)(CloudDisk_SyncFolder**, size_t*);
        auto list = reinterpret_cast<List>(dlsym(library, "OH_CloudDisk_GetSyncFolders"));
        if (!list) return 801;
        CloudDisk_SyncFolder *items = nullptr;
        size_t count = 0;
        auto code = list(&items, &count);
        for (size_t i = 0; items && i < count; ++i) {
            auto &root = items[i];
            auto &info = root.displayNameInfo;
            if (code == 0) emit(context, root.path.value, root.path.length, info.customAlias,
                                info.customAliasLength, info.displayNameResId, root.state == ACTIVE);
            delete[] root.path.value;
            delete[] info.customAlias;
        }
        delete[] items;
        return code;
    }
    if (operation == 1) {
        using Add = CloudDisk_ErrorCode(*)(const CloudDisk_SyncFolder*);
        auto add = reinterpret_cast<Add>(dlsym(library, "OH_CloudDisk_RegisterSyncFolder"));
        CloudDisk_SyncFolder root{location, active ? ACTIVE : INACTIVE, {name, alias, aliasLength}};
        return add ? add(&root) : 801;
    }
    if (operation == 2) {
        using Rename = CloudDisk_ErrorCode(*)(CloudDisk_SyncFolderPath, const char*, size_t);
        auto rename = reinterpret_cast<Rename>(dlsym(library, "OH_CloudDisk_UpdateCustomAlias"));
        return rename ? rename(location, alias, aliasLength) : 801;
    }
    const char *symbol = operation == 3 ? "OH_CloudDisk_UnregisterSyncFolder" :
        (active ? "OH_CloudDisk_ActiveSyncFolder" : "OH_CloudDisk_DeactiveSyncFolder");
    auto update = reinterpret_cast<Update>(dlsym(library, symbol));
    return update ? update(location) : 801;
#else
    return 801;
#endif
}
