(() => {
  const nodes = [];
  for (const el of document.querySelectorAll('body *')) {
    if (nodes.length >= 512) break;
    const tag = el.localName;
    const interactive = el.matches('button,input,textarea,a,select,[role],[tabindex],[contenteditable=true]');
    if (!interactive && el.childElementCount) continue;
    const r = el.getBoundingClientRect();
    if (!r.width || !r.height || r.bottom<=0 || r.right<=0 || r.left>=innerWidth || r.top>=innerHeight) continue;
    if (getComputedStyle(el).visibility!=='visible') continue;
    const field = tag==='input'||tag==='textarea';
    const value = field && el.type!=='password' ? el.value : '';
    const text = el.getAttribute('aria-label') || el.title || value || el.placeholder || el.innerText || el.alt || '';
    if (!text && !interactive) continue;
    const role = el.getAttribute('role') || (field?'TextInput':tag==='button'?'Button':tag);
    const frame = {x:Math.round(r.x),y:Math.round(r.y),w:Math.round(r.width),h:Math.round(r.height)};
    nodes.push({id:nodes.length, role, frame, label:text.trim().slice(0,300),
      testID:el.getAttribute('data-testid')||el.id||'', actionable:interactive,focused:el===document.activeElement});
  }
  return {title:document.title.slice(0,100),nodes,unsupported:window.surfaceMissing?.()||[]};
})()
