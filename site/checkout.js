'use strict';

const byId = id => document.getElementById(id);
const quantity = byId('qty');
const form = byId('order');
const pay = byId('pay');
const result = byId('result');
const params = new URLSearchParams(location.search);
const price = n => '$' + (49 * n).toLocaleString('en-US');
const devices = n => n + (n === 1 ? ' PC' : ' PCs');
const unavailable = 'Online checkout is unavailable. Please email support@diskgeek.com.';
let busy = false;

function update() {
  const count = quantity.valueAsNumber;
  const valid = quantity.validity.valid;
  byId('minus').disabled = count <= 1;
  byId('plus').disabled = count >= 1000;
  byId('calc').textContent = valid ? devices(count) + ' × $49' : '$49 per PC';
  byId('amount').textContent = valid ? price(count) : '—';
  byId('error').textContent = valid ? '' : 'Enter a whole number from 1 to 1,000.';
}

for (const [id,delta] of [['plus',1],['minus',-1]]) {
  byId(id).onclick = () => {
    quantity.value = Math.min(1000, Math.max(1, Math.round(quantity.valueAsNumber || 0) + delta));
    update();
  };
}
form.oninput = update;
for (const button of document.querySelectorAll('[data-doc]')) {
  button.onclick = () => {
    const license = button.dataset.doc === 'license';
    byId('license').hidden = !license;
    byId('refund').hidden = license;
    byId('heading').textContent = license ? 'Business License · DGX-BIZ-1.0' : 'Refund policy';
    byId('doc').showModal();
    byId('doc').scrollTop = 0;
  };
}
byId('close').onclick = () => byId('doc').close();

async function purchase() {
  byId('buy').hidden = false;
  update();
  try {
    const response = await fetch('/api/commerce/config',{cache:'no-store',signal:AbortSignal.timeout(8000)});
    if (!response.ok || (await response.json()).enabled !== true) throw Error();
    pay.disabled = false;
  } catch {
    byId('error').textContent = unavailable;
    form.oninput = () => { update(); byId('error').textContent = unavailable; };
  }
}

form.onsubmit = async event => {
  event.preventDefault();
  if (busy || pay.disabled) return;
  busy = pay.disabled = true;
  pay.textContent = 'Opening Creem…';
  const order = {
    units:quantity.valueAsNumber, company:byId('org').value.trim(), email:byId('email').value.trim(),
    agreement:'DGX-BIZ-1.0', accepted:byId('accept').checked
  };
  try {
    const response = await fetch('/api/commerce/checkout',{
      method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(order),
      signal:AbortSignal.timeout(20000)
    });
    if (response.status === 400) throw Error('Check your details. For help with your organization name, email support@diskgeek.com.');
    if (response.status === 429) throw Error('Please wait a minute before trying again.');
    if (!response.ok) throw Error(unavailable);
    const {url,checkout,token} = await response.json();
    const destination = new URL(url);
    if (!['https://checkout.creem.io','https://www.creem.io','https://creem.io'].includes(destination.origin))
      throw Error(unavailable);
    sessionStorage.setItem('dgx-'+checkout,JSON.stringify({...order,token,checkout,expires:Date.now()+7200000}));
    sessionStorage.setItem('dgx-current',checkout);
    history.replaceState({checkout},'');
    document.dispatchEvent(new Event('dgx-checkout'));
    location.assign(destination.href);
  } catch (error) {
    busy = pay.disabled = false;
    pay.textContent = 'Continue to Creem →';
    byId('error').textContent = error.message.startsWith('Check your') || error.message.startsWith('Please wait')
      ? error.message : unavailable;
  }
};

const messages = {
  pending:['Checking payment','Waiting for confirmation from Creem. Please don’t pay again.'],
  missing:['Check your email','We couldn’t verify this order in this tab. Check for your Creem receipt or contact support before paying again.'],
  queued:['Preparing your certificate','We’ll email your English PDF certificate. You can close this page.'],
  sent:['Certificate sent','Look for an email from license@diskgeek.com. Keep the PDF with your Creem receipt. No activation key is needed.'],
  review:['Order under review','Please contact support with your Creem receipt so we can verify your license details.'],
  failed:['Delivery needs attention','Please contact support with your order reference. You don’t need to pay again.'],
  refunded:['Payment refunded','This order no longer grants commercial rights.'],
  refund_review:['Refund under review','Contact support for confirmation of your license status.'],
  disputed:['Payment under review','Certificate delivery is paused while the dispute is reviewed.']
};

function element(tag,text,className) {
  const node = document.createElement(tag);
  node.textContent = text;
  if (className) node.className = className;
  return node;
}

function show(data,session) {
  const state = data.state === 'sending' ? 'queued' : data.state;
  const [title,copy] = messages[state] || messages.missing;
  result.hidden = false;
  result.replaceChildren();
  if (data.order) result.append(element('span','✓ Payment confirmed','tick'));
  const heading = element('h1','Disk Geek X Business');
  const icon = document.querySelector('.summary img').cloneNode();
  icon.alt = '';
  heading.prepend(icon);
  const status = element('div','','status');
  const detail = element('div','');
  detail.append(element('h2',title),element('p',copy));
  if (['queued','sent','failed'].includes(state)) status.append(byId('mail-icon').content.cloneNode(true));
  status.append(detail);
  result.append(heading,status);
  if (!data.order) return;
  const rows = [['Order reference',data.order]];
  if (state !== 'review') {
    rows.unshift(['Licensee',session.company],['Email',session.email],
      ['Devices',devices(data.units)],['Subtotal',price(data.units)+' USD before tax']);
  }
  if (data.serial) rows.push(['Certificate',data.serial]);
  for (const [key,value] of rows) {
    const row = element('div','','row');
    row.append(element('span',key),element('b',value));
    result.append(row);
  }
}

async function check(session,attempt = 0) {
  if (!session || session.expires < Date.now()) return show({state:'missing'});
  try {
    const response = await fetch('/api/commerce/status',{
      cache:'no-store',signal:AbortSignal.timeout(8000),
      headers:{'X-Order-Session':session.token,'X-Checkout-Id':session.checkout}
    });
    if (!response.ok) throw Error();
    const data = await response.json();
    show(data,session);
    if (!['pending','queued','sending'].includes(data.state)) return;
    if (attempt >= 20) {
      if (data.state === 'pending') show({state:'missing'});
      return;
    }
  } catch {
    if (attempt >= 3) return show({state:'missing'});
  }
  setTimeout(() => check(session,attempt+1),3000);
}

if (params.has('complete') || params.has('checkout_id')) {
  show({state:'pending'});
  try {
    const id = params.get('checkout_id') || sessionStorage.getItem('dgx-current');
    const session = JSON.parse(sessionStorage.getItem('dgx-'+id));
    if (session) history.replaceState(null,'','?complete=1&checkout_id='+encodeURIComponent(session.checkout));
    check(session);
  } catch {
    show({state:'missing'});
  }
} else {
  if (history.state?.checkout) {
    try {
      const previous = JSON.parse(sessionStorage.getItem('dgx-'+history.state.checkout));
      if (previous?.expires > Date.now()) {
        byId('org').value = previous.company;
        byId('email').value = previous.email;
        quantity.value = previous.units;
      }
    } catch {
      // Storage may be disabled or cleared after leaving the checkout.
    }
  }
  byId('accept').checked = false;
  purchase();
  window.addEventListener('pageshow',event => {
    if (event.persisted) {
      byId('accept').checked = false;
      busy = false;
      pay.textContent = 'Continue to Creem →';
      pay.disabled = true;
      purchase();
    }
  });
}
