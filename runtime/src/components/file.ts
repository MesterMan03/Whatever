import { _fileCallbacks, _send, nextReqId } from "../shared.ts";

function write(path: string, data: string, atomic: boolean): Promise<void> {
  return new Promise((resolve, reject) => {
    const request_id = nextReqId();
    _fileCallbacks.set(request_id, { resolve: () => resolve(), reject });
    _send({
      type: "FileWriteText",
      atomic,
      request_id,
      path,
      data,
    });
  });
}

/** Sandboxed per-mod file I/O. Paths must not contain `..`. */
export const File = {
  /** Write a UTF-8 string to a sandboxed file for this mod. */
  write(path: string, data: string): Promise<void> {
    return write(path, data, false);
  },
  /** Atomically replace one UTF-8 file in this mod's storage. */
  writeAtomic(path: string, data: string): Promise<void> {
    return write(path, data, true);
  },

  /** Read a sandboxed file for this mod and return its contents as a UTF-8 string. */
  read(path: string): Promise<string> {
    return new Promise((resolve, reject) => {
      const request_id = nextReqId();
      _fileCallbacks.set(request_id, {
        resolve: (b64) => resolve(Buffer.from(b64!, "base64").toString("utf8")),
        reject,
      });
      _send({ type: "FileRead", request_id, path });
    });
  },

  /** Sorted immediate file names, or directory names when directories is true. */
  list(path: string, directories = false): Promise<string[]> {
    return new Promise((resolve, reject) => {
      const request_id = nextReqId();
      _fileCallbacks.set(request_id, {
        resolve: (b64) => {
          try {
            resolve(JSON.parse(Buffer.from(b64!, "base64").toString("utf8")));
          } catch (error) {
            reject(error);
          }
        },
        reject,
      });
      _send({ type: "FileList", request_id, path, directories });
    });
  },

  /** Delete a sandboxed file for this mod. */
  delete(path: string): Promise<void> {
    return new Promise((resolve, reject) => {
      const request_id = nextReqId();
      _fileCallbacks.set(request_id, { resolve: () => resolve(), reject });
      _send({ type: "FileDelete", request_id, path });
    });
  },
};
