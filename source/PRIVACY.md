# Privacy

Logilator has no telemetry, analytics, advertising or accounts of its own.

It connects to:

- **Exchanges**, for market data. They see your IP address and what you request.
- **Bybit or OKX demo trading**, only after you connect a demo key.
- **Your AI provider** (Groq, OpenRouter, NVIDIA or Cloudflare), only if you use
  Logic AI. It receives your messages and the current calculator values.
- **api.flowsurface.com**, only if you open the indicator catalogue, and
  **data.flowsurface.com**, only if you turn on ticker sparklines (off by
  default). These belong to the upstream Flowsurface project.

API keys are kept in the system keychain. Settings, logs and your journal are
stored unencrypted on your computer. If you set up a proxy or your own data
server, traffic goes there too; data-server connections accept self-signed
certificates, so use only trusted networks.
