import { test } from "node:test";
import assert from "node:assert/strict";
import { invoke } from "../platforms/mp-wechat/index.ts";

test("Mini Program file operations preserve binary slices and protect existing files", async () => {
  const root = "wxfile://usr";
  const files = new Map();
  const fs = {
    accessSync(path) {
      if (!files.has(path)) throw Error("Missing file");
    },
    statSync(path) {
      return { size: files.get(path).byteLength, isDirectory: () => false };
    },
    readFileSync(path, encoding, offset, length) {
      assert.equal(encoding, undefined);
      return files.get(path).slice(offset, offset + length);
    },
    writeFileSync(path, bytes) {
      assert.ok(bytes instanceof ArrayBuffer);
      files.set(path, bytes);
    },
  };
  globalThis.wx = {
    env: { USER_DATA_PATH: root },
    getFileSystemManager: () => fs,
  };
  const path = root + "/input.bin";
  const data = new Uint8Array([255, 4, 0, 128]).buffer;
  await invoke({ op: "write", path }, data);
  const part = await invoke({ op: "read", path, offset: 1, count: 20 });
  assert.deepEqual([...new Uint8Array(part)], [4, 0, 128]);
  const end = await invoke({ op: "read", path, offset: 4, count: 5 });
  assert.ok(end instanceof ArrayBuffer && end.byteLength === 0);
  const install = { op: "install", path: root, name: "input.bin" };
  await assert.rejects(invoke(install, part), /File exists/);
  await assert.rejects(invoke({ op: "write", path }, part), /File exists/);
  assert.equal(files.get(path), data);
  await invoke({ ...install, overwrite: true }, part);
  assert.equal(files.get(path), part);
});
