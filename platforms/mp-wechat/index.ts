type Request = {
  op: string;
  multiple: boolean;
  path: string;
  destination: string;
  name: string;
  directory: boolean;
  create: boolean;
  offset: number;
  count: number;
  suggestedName: string;
  overwrite: boolean;
  types: { extensions: string[] }[];
};
type Entry = { path: string; name: string; size?: number; directory: boolean };
export async function invoke(
  r: Request,
  bytes?: ArrayBuffer,
): Promise<Entry[] | Entry | ArrayBuffer | null> {
  const fs = wx.getFileSystemManager();
  function info(path: string): Entry {
    const stat = fs.statSync(path) as { size: number; isDirectory(): boolean };
    return {
      path,
      name: path.split("/").pop() || "",
      size: stat.size,
      directory: stat.isDirectory(),
    };
  }
  if (r.op === "open") {
    const extensions: string[] = [];
    for (const group of r.types) extensions.push(...group.extensions);
    return new Promise((resolve, reject) =>
      wx.chooseMessageFile({
        count: r.multiple ? 100 : 1,
        type: "file",
        extension: extensions.length ? extensions : undefined,
        success: (res: {
          tempFiles: { path: string; name: string; size: number }[];
        }) =>
          resolve(
            res.tempFiles.map((f) => ({
              path: f.path,
              name: f.name,
              size: f.size,
              directory: false,
            })),
          ),
        fail: (err: { errMsg: string }) =>
          err.errMsg.includes("cancel") ? resolve([]) : reject(err),
      }),
    );
  }
  const root = wx.env.USER_DATA_PATH;
  switch (r.op) {
    case "directory":
      return [info(root)];
    case "save":
      return [
        {
          path: root + "/" + (r.suggestedName || "download"),
          name: r.suggestedName || "download",
          directory: false,
        },
      ];
    case "copy":
      fs.copyFileSync(r.path, r.destination);
      return null;
    case "read": {
      const size = info(r.path).size || 0;
      if (r.offset >= size || !r.count) return new ArrayBuffer(0);
      return fs.readFileSync(
        r.path,
        undefined,
        r.offset,
        Math.min(size - r.offset, r.count),
      ) as ArrayBuffer;
    }
    case "stat":
      return info(r.path);
    case "list":
      return fs.readdirSync(r.path).map((n: string) => info(r.path + "/" + n));
    case "child": {
      const path = r.path + "/" + r.name;
      if (r.create) {
        try {
          fs.accessSync(path);
        } catch {
          fs.mkdirSync(path, true);
        }
      }
      return info(path);
    }
    case "install":
    case "write": {
      const path = r.op === "install" ? r.path + "/" + r.name : r.path;
      if (!bytes) throw Error("Missing file data");
      if (!r.overwrite) {
        let exists = true;
        try {
          fs.accessSync(path);
        } catch {
          exists = false;
        }
        if (exists) throw Error("File exists");
      }
      fs.writeFileSync(path, bytes);
      return null;
    }
    case "release":
      return null;
    case "reveal":
      await wx.openDocument({ filePath: r.path, showMenu: true });
      return null;
    default:
      throw Error("Unsupported file operation");
  }
}
