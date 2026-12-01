> [!NOTE]
> This page provides technical information on Ironbar's IPC protocol.
> For most users, you can use the [CLI](/dynamic-content/controlling-ironbar#cli).

The server listens on a Unix socket.
The path is printed on startup, and can usually be found at `/run/user/$UID/ironbar-ipc.sock`.

Commands and responses are sent as JSON objects.
The JSON should be minified and must NOT contain any `\n` characters.
Similarly, the response will be minified and sent as a single line.

Commands will have a `command` key, and a `subcommand` key when part of a sub-command.

The full spec is detailed below, and also available as a JSON schema hosted at the following:
<https://f.ironb.ar/schema-ipc.json>

```shell
λ echo '{"command":"ping"}' | socat - UNIX-CONNECT:/run/user/1000/ironbar-ipc.sock
{"type":"ok"}
```

## Commands

%properties:ipc:root%

## Responses

### `ok`

The operation completed successfully, with no response data.

```json
{
  "type": "ok"
}
```

### `ok_value`

The operation completed successfully, with response data.

```json
{
  "type": "ok_value",
  "value": "3730718720"
}
```

### `multi`

The operation completed successfully on multiple objects, with response data.

```json
{
  "type": "multi",
  "values": ["true", "false"]
}
```

### `error`

The operation failed.

Message is optional.

```json
{
  "type": "error",
  "message": "Invalid bar name"
}
```
