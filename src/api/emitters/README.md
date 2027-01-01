# HTTP emitter

Start the local API and open **HTTP emitter** in its settings. Enter an ID, full URL, method, content type and optional body. Use a trusted HTTPS receiver. Plain HTTP is available for a loopback or private IP address and offers no encryption. Do not put secrets in addresses or commands.

Select **Review HTTP request**. Verify every field. **Send now** sends one request. **Allow once** permits any authenticated local controller to trigger that exact request for 30 seconds. Use **Revoke** to cancel. Locking output, entering Edit, or stopping the API ends the grant. A request already handed to the network may still complete. A successful command response means the desk accepted the request. Check the API panel for the receiver's HTTP result before trying again.

For example, configure ID `lighting`, POST, JSON, and the body `{"look":"house"}`. An authenticated controller may then send either form.

```json
{"action":"emit_action","emitter":"lighting"}
```

```json
{"action":"emit_action","emitter":"lighting","templateValues":[{"name":"look","value":"house"}]}
```

The legacy `send_rest_command` must match the locally reviewed URL, method, contentType and payload. Send it over POST or WebSocket. The request uses the locally reviewed bytes. Redirects, URL credentials, query strings, response bodies, cookies, arbitrary headers and interpolation are unsupported. This implementation supports one session-only HTTP emitter, with no OSC or MIDI templates.
