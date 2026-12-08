// Copy buttons for the install commands. Without JavaScript they stay hidden
// and the commands can still be selected and copied by hand.
const messages = document.documentElement.lang === 'es'
  ? { ok: 'Copiado', fail: 'No se pudo copiar' }
  : { ok: 'Copied', fail: 'Copy failed' };
const timers = new WeakMap();
let lastMessage = '';

function report(button, ok) {
  const tip = button.nextElementSibling;
  clearTimeout(timers.get(button));
  button.removeAttribute('data-copied');
  let message = ok ? messages.ok : messages.fail;
  if (message === lastMessage) message += ' ';
  lastMessage = message;
  tip.textContent = '';
  if (ok) button.setAttribute('data-copied', '');
  requestAnimationFrame(() => (tip.textContent = message));
  timers.set(button, setTimeout(() => {
    button.removeAttribute('data-copied');
    tip.textContent = '';
  }, 2000));
}

async function copy(button, target) {
  const text = target.innerText.trim();
  if (!text) return;
  try {
    await navigator.clipboard.writeText(text);
    report(button, true);
  } catch {
    report(button, false);
  }
}

for (const button of document.querySelectorAll('.copy-button')) button.hidden = false;

if ('CommandEvent' in window) {
  document.addEventListener('command', (event) => {
    if (event.command === '--copy') copy(event.source, event.target);
  }, true);
} else {
  document.addEventListener('click', (event) => {
    if (event.defaultPrevented) return;
    const button = event.target.closest('button[command="--copy"]');
    if (!button) return;
    const target = document.getElementById(button.getAttribute('commandfor'));
    if (target) copy(button, target);
  });
}
