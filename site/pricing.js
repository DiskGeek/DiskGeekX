// Keep email ordering available when commerce is offline.
async function enableCheckout() {
  try {
    const response = await fetch('/api/commerce/config', {cache:'no-store',signal:AbortSignal.timeout(8000)});
    if (!response.ok || (await response.json()).enabled !== true) return;
    const button = document.getElementById('business-order');
    button.href = '/checkout';
    button.textContent = 'Buy Business →';
  } catch {
    // The original mail link still works.
  }
}
enableCheckout();
