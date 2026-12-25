import { common, abilityAccessCtrl } from '@kit.AbilityKit'
import { UIContext } from '@kit.ArkUI'
import fs from '@ohos.file.fs'
import fileUri from '@ohos.file.fileuri'
import picker from '@ohos.file.picker'
import fileShare from '@ohos.fileshare'
import { util } from '@kit.ArkTS'

interface Group { extensions: string[] }
interface StorageCapabilities {
  pickDirectory:boolean
  persistDirectory:boolean
  cloudDisk:boolean
  openInFileManager:boolean
  downloadDirectory:boolean
}
interface Request {
  op: string
  destination: string
  types: Group[]
  multiple: boolean
  initialDirectory?: string
  persistent: boolean
  suggestedName?: string
  path: string
  bookmark: string
  offset: number
  count: number
  data: string
}
interface Entry {
  path: string
  name: string
  directory: boolean
  size?: number
  modified?: number
  bookmark?: string
}
const active = new Map<string, fileShare.PolicyInfo>()
function policy(uri: string): fileShare.PolicyInfo {
  return { uri: uri, operationMode: fileShare.OperationMode.READ_MODE | fileShare.OperationMode.WRITE_MODE }
}
async function entry(uri: string, directory: boolean, persist: boolean, restore: boolean): Promise<Entry> {
  const url = new fileUri.FileUri(uri)
  const path = url.path
  const grant = policy(uri)
  let added = false
  let activated = false
  try {
    if (persist && !active.has(path)) {
      if (!(await fileShare.checkPersistentPermission([grant]))[0]) {
        if (restore) throw new Error('Directory access was revoked')
        await fileShare.persistPermission([grant])
        added = true
      }
      await fileShare.activatePermission([grant])
      activated = true
    }
    const local = await fs.access(path)
    if (directory && !local) throw new Error('This folder is not accessible as a local path')
    const result: Entry = { path: local ? path : uri, name: url.name, directory: directory }
    if (directory) await fs.listFile(path, { listNum: 1 })
    if (local) {
      const info = await fs.stat(path)
      result.size = info.size
      result.modified = info.mtime * 1000
    }
    if (persist) {
      result.bookmark = uri
      active.set(path, grant)
    }
    return result
  } catch (error) {
    if (activated) await fileShare.deactivatePermission([grant])
    if (added) await fileShare.revokePermission([grant])
    throw error as Error
  }
}
export async function invoke(method: string, args: Object[], context: common.UIAbilityContext, ui: UIContext): Promise<Object | null> {
  const r = args[0] as Request
  if (r.op === 'capabilities') {
    const pick = canIUse('SystemCapability.FileManagement.UserFileService.FolderSelection')
    const service = canIUse('SystemCapability.FileManagement.UserFileService')
    const persist = pick && canIUse('SystemCapability.FileManagement.AppFileService.FolderAuthorization') &&
      abilityAccessCtrl.createAtManager().checkAccessTokenSync(context.applicationInfo.accessTokenId,
      'ohos.permission.FILE_ACCESS_PERSIST') === abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED
    const caps:StorageCapabilities = {pickDirectory: pick, persistDirectory: persist,
      cloudDisk: canIUse('SystemCapability.FileManagement.CloudDiskManager'),
      openInFileManager: service, downloadDirectory: service}
    return caps
  }
  const dialog = new picker.DocumentViewPicker(context)
  if (r.op === "downloads") {
    const options = new picker.DocumentSaveOptions()
    options.pickerMode = picker.DocumentPickerMode.DOWNLOAD
    const result = await dialog.save(options)
    if (!result.length) return null
    return await entry(result[0], true, false, false)
  }
  if (r.op === 'open' || r.op === 'directory' || r.op === 'save') {
    const result: Entry[] = []
    let uris: string[] = []
    const suffixes = r.types.flatMap((group: Group): string[] => group.extensions.map((ext: string): string => '.' + ext))
    if (r.op === 'save') {
      const save = new picker.DocumentSaveOptions()
      save.newFileNames = [r.suggestedName ?? 'Untitled']
      if (r.initialDirectory) save.defaultFilePathUri = fileUri.getUriFromPath(r.initialDirectory)
      uris = await dialog.save(save)
    } else {
      const select = new picker.DocumentSelectOptions()
      select.maxSelectNumber = r.multiple ? 100 : 1
      if (r.op === 'directory') select.selectMode = picker.DocumentSelectMode.FOLDER
      else if (suffixes.length) select.fileSuffixFilters = suffixes
      if (r.initialDirectory) select.defaultFilePathUri = fileUri.getUriFromPath(r.initialDirectory)
      uris = await dialog.select(select)
    }
    for (const uri of uris) result.push(await entry(uri, r.op === 'directory', r.persistent && r.op === 'directory', false))
    return result
  }
  if (r.op === 'restore') return await entry(r.bookmark, true, true, true)
  if (r.op === 'release' || r.op === 'revoke') {
    const grant = active.get(r.path)
    if (grant) {
      await fileShare.deactivatePermission([grant])
      active.delete(r.path)
    }
    if (r.op === 'revoke') await fileShare.revokePermission([policy(r.bookmark)])
    return null
  }
  if (r.op === 'copy') {
    const source=await fs.open(r.path,fs.OpenMode.READ_ONLY)
    try {
      const target=await fs.open(r.destination,fs.OpenMode.WRITE_ONLY)
      try {
        const from=await fs.stat(source.fd)
        const to=await fs.stat(target.fd)
        if (from.location === to.location && from.ino === to.ino) {
          throw new Error('Source and destination may refer to the same file')
        }
        await fs.copyFile(source.fd, target.fd)
      } finally { await fs.close(target) }
    } finally { await fs.close(source) }
    return null
  }
  if (r.op === 'reveal') {
    const uri = r.path.startsWith('file://') ? r.path : fileUri.getUriFromPath(r.path)
    await context.openLink('filemanager://openDirectory', { parameters: { fileUri: uri } })
    return null
  }
  if (r.op === 'stat') return await entry(r.path, false, false, false)
  if (r.op === 'read' || r.op === 'write') {
    const file = await fs.open(r.path, r.op === 'read' ? fs.OpenMode.READ_ONLY : fs.OpenMode.WRITE_ONLY | fs.OpenMode.TRUNC)
    const codec = new util.Base64Helper()
    try {
      if (r.op === 'read') {
        const buffer = new ArrayBuffer(r.count)
        const len = await fs.read(file.fd, buffer, { offset: r.offset, length: r.count })
        return codec.encodeToStringSync(new Uint8Array(buffer, 0, len))
      }
      const data = codec.decodeSync(r.data)
      let pos = 0
      while (pos < data.byteLength) {
        const n = await fs.write(file.fd, data.buffer.slice(pos), { offset: pos })
        if (n <= 0) throw new Error('Short write')
        pos += n
      }
      return null
    } finally {
      await fs.close(file.fd)
    }
  }
  throw new Error('Unsupported file operation')
}
