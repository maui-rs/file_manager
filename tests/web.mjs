import { test } from "node:test";
import assert from "node:assert/strict";
import { fromBlob, invoke, transfer } from "../platforms/web/index.js";
const call = async (op, path, extra) =>
  JSON.parse(await invoke(JSON.stringify({op, path, ...extra})));
globalThis.window = globalThis;

test("unavailable pickers and user cancellation have distinct results", async () => {
  assert.equal((await call("capabilities")).pickDirectory, false);
  await assert.rejects(call("directory"), /unavailable/);
  window.showDirectoryPicker = async () => { throw new DOMException("Cancelled","AbortError"); };
  assert.deepEqual(await call("directory"), []);
});

test("stream a Blob to a picked child and release descendants with their parent", async () => {
  const result = [];
  const file = { name: "item.txt", kind: "file",
    createWritable: async () => new WritableStream({write: bytes => result.push(bytes)}),
    getFile: async () => new File(result, "item.txt")
  };
  window.showDirectoryPicker = async () => ({
    name: "docs", kind: "directory", async *values() { yield file; }
  });
  const [root] = await call("directory");
  const [child] = await call("list", root.path);
  const blob = JSON.parse(fromBlob(new Blob(["a".repeat(262144), "done"])));
  await call("copy",blob.path,{destination:child.path});
  const read = (offset, count) => transfer(JSON.stringify({op:"read",path:child.path,offset,count}),new Uint8Array());
  assert.equal(new TextDecoder().decode(await read(262144,4)), "done");
  const binary = new Uint8Array([0, 128, 255, 0]);
  await transfer(JSON.stringify({op:"write",path:child.path}), binary);
  assert.deepEqual(await read(262148,4),binary);
  await call("release",root.path);
  await assert.rejects(call("stat",child.path), /released/);
  await call("release",blob.path);
  await assert.rejects(call("stat",blob.path), /released/);
});
