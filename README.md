Project 2 (version 0.5.0, early test build)

Run Project2.exe.

Pages: Main, Logic AI and Journal. The tab bar is hidden above the window.
Move the pointer to the top edge, or press Tab (Shift+Tab goes back).

Calculator: choose "Position Calculator" in any empty pane.

Bybit DEMO orders (no real money):
1. On bybit.com, switch to Demo Trading and create an API key there with
   order and position permission only. No withdrawal permission.
2. In the demo account use Isolated Margin and One-Way mode.
3. Open a Bybit USDT candlestick chart, then pick it in the calculator.
4. Paste the key and secret, press Connect.
5. Press "Review ... order", check it, then "Place order".
Then confirm in Bybit Demo Trading that the order, stop and target are there.

OKX DEMO orders:
1. In OKX, switch to Demo trading and create a Demo Trading API key with
   Read and Trade permission only. Note its passphrase.
2. In the demo account use futures mode and net (one-way) position mode.
3. Open an OKX USDT perpetual candlestick chart, then pick it in the calculator.
4. Paste key, secret and passphrase, press Connect, then review and place.
Orders use isolated margin. Check the size, stop and target in OKX afterwards.
If OKX says the key does not exist, your account may belong to a regional OKX
site, which this build does not support yet.

Logic AI:
1. Open Logic AI, pick Groq, OpenRouter, NVIDIA or Cloudflare, paste your key.
2. Ask a question, or give a setup. "Use in calculator" fills in the form.
   The AI cannot place orders. You still review and place them yourself.
Your messages and the calculator values are sent to the provider you pick.

Journal: closed trades from your connected demo accounts. Press Refresh to
sync. Export CSV saves to your Downloads folder.

Calculator fees are each exchange's base tier; check yours.

Keys are kept in Windows Credential Manager. "Disconnect key" or "Remove key" removes them.


Windows may show "Windows protected your PC" because the file is not
code-signed. If you got this file directly from the project owner, choose
"More info", then "Run anyway".

Based on Flowsurface (GPL-3.0-or-later). If you share this program, share the
source zip with it.
<img width="1262" height="476" alt="image" src="https://github.com/user-attachments/assets/2132003f-cecc-47e3-94b3-d198be0339a3" />
