// Writes parity fixtures from Logilator's own code.
// Usage: node generate.cjs <logilator dir> <output.json>
const fs = require('fs'), path = require('path');
const [dir, out] = process.argv.slice(2);
const server = fs.readFileSync(path.join(dir, 'server.js'), 'utf8');
const html = fs.readFileSync(path.join(dir, 'public/index.html'), 'utf8');
const cut = (src, from, to) => {
  const a = src.indexOf(from), b = src.indexOf(to, a);
  if (a < 0 || b < 0) throw new Error('not found: ' + from);
  return src.slice(a, b);
};
const serverCode = cut(server, 'function decimalsOf', '/* ------') + cut(server, 'function buildPlan', '/* ------');
const buildPlan = new Function(`const MAKER_FEE=0.0002,TAKER_FEE=0.00055,LIQ_BUFFER_PCT=0.7,SL_ORDER_TYPE='Market',SL_LIMIT_BUFFER_PCT=2;
class UserError extends Error {}
${serverCode}; return buildPlan;`)();
const calcCode = cut(html, 'function calculatePosition()', '// ===== Local Order Panel');
function preview(t) {
  const els = {};
  const el = n => els[n] || (els[n] = { value: '', innerText: '', textContent: '', className: '', hidden: false });
  const input = { balanceInput: t.balance, riskPctInput: t.riskAmt / t.balance * 100, riskAmtInput: t.riskAmt,
    entryPriceInput: t.entry, stopLossInput: t.stopLoss, takeProfitInput: t.takeProfit };
  for (const [k, v] of Object.entries(input)) el(k).value = String(v);
  const names = [...new Set(calcCode.match(/\b(?:out[A-Z]\w*|\w+Input|costNote|liquidityBlock|liquidityStatus)\b/g))];
  let error = false;
  new Function(...names, 'currentMode', 'BYBIT_MAKER_FEE', 'BYBIT_TAKER_FEE', 'bybitAvailable',
    'saveState', 'updateOrderLabel', 'clearError', 'resetOutputs', 'showError', calcCode + '; calculatePosition();')(
    ...names.map(el), t.mode, 0.0002, 0.00055, null, () => {}, () => {}, () => {}, () => {}, () => { error = true; });
  if (error) return null;
  const n = k => parseFloat(el(k).innerText);
  return { notional: el('outNotional').innerText, leverage: el('outLeverage').innerText, margin: el('outMargin').innerText,
    profit: el('outProfit').innerText, rr: el('outRR').innerText, netProfit: el('outNetProfit').innerText,
    netLoss: el('outNetLoss').innerText, liqWarning: el('liquidityStatus').innerText.startsWith('WARNING') };
}
let seed = 12345;
const rnd = () => (seed = (seed * 48271) % 2147483647) / 2147483647;
const markets = [['0.10', '0.001', '0.001', '1190', '100'], ['0.01', '0.01', '0.01', '8000', '100'],
  ['0.001', '0.1', '0.1', '80000', '75'], ['0.00001', '1', '1', '5000000', '50'], ['0.0001', '10', '10', '900000', '25']];
const basePrice = [97000, 3400, 210, 0.38, 2.3];
const cases = [];
for (let i = 0; i < +(process.env.CASES || 3000); i++) {
  const m = Math.floor(rnd() * markets.length);
  const [tick, step, minQty, maxQty, maxLev] = markets[m];
  const mode = rnd() < 0.5 ? 'long' : 'short';
  const entry = +(basePrice[m] * (0.5 + rnd())).toPrecision(2 + Math.floor(rnd() * 8));
  const dir = (mode === 'long' ? 1 : -1) * (rnd() < 0.03 ? -1 : 1);
  const stopLoss = +(entry * (1 - dir * (0.0005 + rnd() ** 2 * 0.2))).toPrecision(8);
  const takeProfit = +(entry * (1 + dir * (0.0005 + rnd() * 0.3))).toPrecision(8);
  const balance = +(10 + rnd() ** 2 * 50000).toFixed(2);
  const frac = rnd() < 0.2 ? 0.5 + rnd() * 0.5 : 0.001 + rnd() ** 2 * 0.3;
  const riskAmt = Math.min(balance, +(balance * frac).toFixed(2) || 0.01);
  const t = { mode, balance, riskAmt, entry, stopLoss, takeProfit };
  const inst = { priceFilter: { tickSize: tick }, lotSizeFilter: { qtyStep: step, minOrderQty: minQty, maxOrderQty: maxQty },
    leverageFilter: { minLeverage: '1', maxLeverage: maxLev } };
  let plan = null, error = null;
  try {
    const p = buildPlan({ symbol: 'X', ...t }, inst);
    plan = Object.fromEntries(['entry', 'stopLoss', 'takeProfit', 'qty', 'notional', 'leverage', 'risk', 'grossProfit', 'netProfit', 'lossWithFees', 'liqEst'].map(k => [k, p[k]]));
  } catch (e) {
    const s = e.message;
    error = /must be/.test(s) ? 'WrongSide' : /below Bybit/.test(s) ? 'BelowMinimumQty' : /maximum order size/.test(s) ? 'AboveMaximumQty'
      : /Required leverage/.test(s) ? 'LeverageTooHigh' : /liquidat/.test(s) ? 'LiquidationBeforeStop' : 'UNKNOWN ' + s;
  }
  cases.push({ t, m: { tick, step, minQty: +minQty, maxQty: +maxQty, maxLev: +maxLev }, plan, error, preview: preview(t) });
}
fs.writeFileSync(out, JSON.stringify(cases));
const count = {}; for (const c of cases) count[c.error || 'ok'] = (count[c.error || 'ok'] || 0) + 1;
console.log(count, 'previews:', cases.filter(c => c.preview).length);
