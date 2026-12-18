# `Message`

Messages carry JSON. Use `Message.notify(id, message)` for one-way delivery and `Message.onNotification(handler)` for notifications. Use one request handler for each supported message. Return `undefined` to ignore a request or any JSON value, including null, to reply. Async handlers are supported. Both registration methods return unsubscribe functions.

```ts
import { Message } from "@whatever-engine/api"
const unsubscribe = Message.onRequest(({ message }) =>
  message === "score" ? 42 : undefined
)
```

```ts
import { Engine, Message } from "@whatever-engine/api"
Engine.on("init", async () => {
  const score = await Message.request("scores", "score", {
    timeoutMs: 3000,
    parse(value) {
      if (typeof value !== "number") throw Error("Expected a numeric score")
      return value
    },
  })
  Engine.log("info", String(score))
})
```

Start requests in `init` or later so the receiving mod can process them. Without a parser the result is `Promise<JsonValue>`. Requests to unavailable peers reject immediately. The timeout defaults to 5000 simulation milliseconds and pauses when simulation ticks stop. Expiration cancels the native reply route. Treat the raw event token as opaque. Legacy `sendAndForget`, `send` and `registerMessageHandler` remain available. Legacy handlers ignore null.
