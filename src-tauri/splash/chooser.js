const invoke = window.__TAURI__.core.invoke;
const LABELS = { desktop: 'Desktop window', 'chrome-app': 'Browser app window', 'chrome-tab': 'Browser tab', native: 'Native (Rust)' };
const NOTES = {
  desktop: 'A window of its own, outside the browser.',
  'chrome-app': 'A Chrome window with no tabs or address bar.',
  'chrome-tab': 'A tab in your browser.',
  native: 'A window drawn by the Rust client, without a browser engine.',
};
const list = document.querySelector('#engines');
const error = document.querySelector('#error');
async function load() {
  const state = await invoke('engine_choices');
  if (state.error) return void (error.textContent = state.error);
  document.querySelector('#remember').checked = state.remember !== false;
  const engines = (state.engines || []).filter((e) => e.available && LABELS[e.mode]);
  list.replaceChildren(...engines.map((e, i) => {
    const row = document.createElement('label');
    row.className = 'engine';
    const input = Object.assign(document.createElement('input'), { type: 'radio', name: 'engine', value: e.mode, checked: state.openMode ? e.mode === state.openMode : i === 0 });
    const name = document.createElement('span');
    name.textContent = LABELS[e.mode];
    const note = document.createElement('small');
    note.textContent = NOTES[e.mode];
    row.append(input, name, note);
    return row;
  }));
}
document.querySelector('#form').onsubmit = async (event) => {
  event.preventDefault();
  const mode = new FormData(event.target).get('engine');
  if (!mode) return;
  const button = document.querySelector('#open');
  button.disabled = true;
  error.textContent = '';
  const result = await invoke('choose_engine', { mode, remember: document.querySelector('#remember').checked });
  button.disabled = false;
  if (result.error) error.textContent = result.error;
};
load();
