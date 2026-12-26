const handles = new Map();
const item = (
  path,
  name,
  directory = false,
  size = null,
  mime = null,
  modified = null,
) => ({ path, name, directory, size, mime, modified });
function register(file) {
  const path = URL.createObjectURL(file);
  handles.set(path, file);
  return item(
    path,
    file.name || "blob",
    false,
    file.size,
    file.type,
    file.lastModified,
  );
}
export function fromBlob(blob) {
  return JSON.stringify(register(blob));
}
async function source(path) {
  if (handles.has(path)) return handles.get(path);
  if (!path.startsWith("opfs:/")) throw Error("File handle was released");
  let node = await navigator.storage.getDirectory();
  for (const name of path.slice(6).split("/").filter(Boolean)) {
    if (name === "." || name === "..") throw Error("Invalid path");
    node = await node.getDirectoryHandle(name).catch((e) => {
      if (e.name === "TypeMismatchError") return node.getFileHandle(name);
      throw e;
    });
  }
  return node;
}
async function run(r, data) {
  switch (r.op) {
    case "capabilities":
      return { pickDirectory: typeof window.showDirectoryPicker === "function" };
    case "open":
      return await new Promise((resolve, reject) => {
        const input = document.createElement("input");
        input.type = "file";
        input.multiple = r.multiple;
        input.accept = r.types
          .flatMap((g) => [
            ...g.extensions.map((e) => "." + e),
            ...g.mimeTypes,
            ...g.webWildcards,
          ])
          .join(",");
        input.onchange = () => resolve(Array.from(input.files, register));
        input.oncancel = () => resolve([]);
        input.onerror = () => reject(Error("File selection failed"));
        input.click();
      });
    case "save":
      return [
        item(
          "download://" + encodeURIComponent(r.suggestedName || "download"),
          r.suggestedName || "download",
        ),
      ];
    case "directory": {
      if (!window.showDirectoryPicker) throw Error("Directory selection unavailable in this browser");
      try {
        const dir = await showDirectoryPicker({ mode: "readwrite" });
        const id = "folder://" + crypto.randomUUID();
        handles.set(id, dir);
        return [item(id, dir.name, true)];
      } catch (e) {
        if (e.name === "AbortError") return [];
        throw e;
      }
    }
    case "release":
      if (r.path.startsWith("blob:")) URL.revokeObjectURL(r.path);
      handles.delete(r.path);
      for (const key of handles.keys()) {
        if (key.startsWith(r.path + "/")) handles.delete(key);
      }
      return null;
    case "write":
      if (r.path.startsWith("download://")) {
        const a = document.createElement("a");
        a.download = decodeURIComponent(r.path.slice(11));
        a.href = URL.createObjectURL(new Blob([data]));
        a.click();
        setTimeout(() => URL.revokeObjectURL(a.href), 30000);
        return null;
      }
  }
  const raw = await source(r.path);
  if (r.op === "copy") {
    const file = raw.kind === "file" ? await raw.getFile() : raw;
    if (r.destination.startsWith("download://")) {
      const link = document.createElement("a");
      link.download = decodeURIComponent(r.destination.slice(11));
      link.href = URL.createObjectURL(file);
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 30000);
    } else {
      const destination = await source(r.destination);
      await file.stream().pipeTo(await destination.createWritable());
    }
    return null;
  }
  if (r.op === "write") {
    const sink = (await raw.createWritable()).getWriter();
    try {
      await sink.write(data);
      await sink.close();
    } catch (error) {
      await sink.abort().catch(() => {});
      throw error;
    } finally {
      sink.releaseLock();
    }
    return null;
  }
  const file = raw.kind === "file" ? await raw.getFile() : raw;
  if (r.op === "stat")
    return item(
      r.path,
      file.name,
      file.kind === "directory",
      file.size,
      file.type,
      file.lastModified,
    );
  if (r.op === "read")
    return new Uint8Array(await file.slice(r.offset, r.offset + r.count).arrayBuffer());
  if (r.op === "list" || r.op === "child") {
    const child = (handle) => {
      const id = r.path + "/" + handle.name;
      handles.set(id, handle);
      return item(id, handle.name, handle.kind === "directory");
    };
    if (r.op === "child")
      return child(await raw.getDirectoryHandle(r.name, { create: r.create }));
    const list = [];
    for await (const handle of raw.values()) list.push(child(handle));
    return list;
  }
  if (r.op === "install") {
    if (!r.overwrite) {
      try {
        await raw.getFileHandle(r.name);
        throw Error("File already exists");
      } catch (e) {
        if (e.name !== "NotFoundError") throw e;
      }
    }
    const dest = await raw.getFileHandle(r.name, { create: true });
    const sink = (await dest.createWritable()).getWriter();
    try {
      await sink.write(data);
      await sink.close();
    } catch (e) {
      await sink.abort();
      throw e;
    } finally {
      sink.releaseLock();
    }
    return null;
  }
  throw Error("Operation unsupported in a browser");
}
export async function invoke(input) {
  return JSON.stringify(await run(JSON.parse(input)));
}
export async function transfer(input, data) {
  const request = JSON.parse(input);
  if (!(data instanceof Uint8Array)) throw TypeError("Expected a byte buffer");
  return (await run(request, data)) ?? new Uint8Array();
}
