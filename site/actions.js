(() => {
  function show(title, html) {
    const dialog = document.createElement('dialog');
    dialog.className = 'dgx-modal';
    dialog.setAttribute('aria-labelledby', 'dgx-title');
    dialog.innerHTML = '<button class="close" aria-label="Close">×</button><h2 id="dgx-title"></h2>' + html;
    dialog.querySelector('h2').textContent = title;
    dialog.querySelector('button').onclick = () => dialog.close();
    dialog.onclose = () => dialog.remove();
    document.body.append(dialog);
    dialog.showModal();
    return selector => dialog.querySelector(selector);
  }
  async function copy(button, value) {
    try {
      await navigator.clipboard.writeText(value);
      button.textContent = 'Copied ✓';
    } catch {
      const field = document.createElement('textarea');
      field.readOnly = true;
      field.value = value;
      button.after(field);
      field.onblur = () => field.remove();
      field.select();
    }
  }
  if (!window.HTMLDialogElement) return;
  document.querySelectorAll('.trial-link').forEach(link => {
    link.onclick = event => {
      event.preventDefault();
      const get = show('Business trial', '<form><label>Organization<input name="org" required maxlength="90"></label><label>Windows PCs<input name="pcs" type="number" min="1" max="999999" required value="10"></label><label>Use case<input name="use" required maxlength="160"></label><button class="go">Preview request</button></form><div hidden><textarea readonly rows="7" aria-label="Email preview"></textarea><a class="go">Open email app ↗</a><span class="pair"><button class="edit">Edit details</button><button class="copy">Copy email</button></span></div>');
      get('form').onsubmit = e => {
        e.preventDefault();
        const data = new FormData(e.target);
        const body = 'Organization: '+data.get('org')+'\nPCs: '+data.get('pcs')+'\nUse case: '+data.get('use');
        get('textarea').value = 'To: support@diskgeek.com\nSubject: Disk Geek X business trial\n\n'+body;
        get('a').href = link.href+'&body='+encodeURIComponent(body);
        if(get('.copy')) get('.copy').textContent = 'Copy email';
        get('form').hidden = true;
        get('div').hidden = false;
        get('a').focus();
      };
      get('.edit').onclick = () => {
        get('form').hidden = false;
        get('div').hidden = true;
        get('input').focus();
      };
      get('.copy').onclick = e => copy(e.target,get('textarea').value);
    };
  });
  const options = document.querySelector('.release-options');
  if (!options) return;
  fetch('/downloads.json',{cache:'no-store'}).then(r=>r.json()).then(data=>{
    if (!/^v\d+\.\d+\.\d+$/.test(data.tag)) return;
    const mb = type => (data[type].size/1e6).toFixed(2)+' MB';
    const button = document.createElement('button');
    button.className = 'extra-action';
    button.textContent = data.tag+' · '+mb('exe')+' · ZIP & SHA-256';
    options.replaceWith(button);
    button.onclick = () => {
      const get = show('Windows x64 · '+data.tag,'<div class="pair"><button id="exe">EXE</button><button id="zip">ZIP</button></div><p>SHA-256</p><code></code><a class="go"></a><div class="pair"><button id="share">Copy link</button><a id="notes">Release notes ↗</a></div>');
      const base = 'https://github.com/DiskGeek/DiskGeekX/releases/';
      get('#notes').href = base+'tag/'+data.tag;
      function select(type) {
        const name = type==='exe'?'DiskGeekX.exe':'DiskGeekX-'+data.tag+'-win64.zip';
        get('code').textContent = data[type].sha256;
        get('.go').href = base+'download/'+data.tag+'/'+name;
        get('.go').textContent = '↓ '+name;
        for (const key of ['exe','zip']) get('#'+key).setAttribute('aria-pressed',key===type);
        if(get('#share')) get('#share').textContent = 'Copy link';
        if(get('textarea')) get('textarea').value = get('.go').href;
      }
      for (const key of ['exe','zip']) {
        get('#'+key).textContent = key.toUpperCase()+' · '+mb(key);
        get('#'+key).onclick = () => select(key);
      }
      get('#share').onclick = e => copy(e.target,get('.go').href);
      select('zip');
    };
  }).catch(()=>{}); // The static Release link remains usable offline.
})();
