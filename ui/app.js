const { invoke, Channel } = window.__TAURI__.core;
const $ = (id) => document.getElementById(id);

const HISTORY_KEY = 'history';
const HISTORY_MAX = 30;
const samples = { download: [], upload: [] };
let running = false;

// ---------- status ----------
function setStatus(state, text) {
  $('status').dataset.state = state;
  $('statusText').textContent = text;
}
function idleStatus() {
  if (running) return;
  navigator.onLine ? setStatus('ready', 'Ready') : setStatus('offline', 'Offline');
}
window.addEventListener('online', idleStatus);
window.addEventListener('offline', idleStatus);

// ---------- live trace ----------
function drawTrace() {
  const all = [...samples.download, ...samples.upload].map((s) => s.mbps);
  const top = Math.max(1, ...all) * 1.15;
  for (const phase of ['download', 'upload']) {
    const line = $(phase === 'download' ? 'lineDownload' : 'lineUpload');
    line.setAttribute('points', samples[phase]
      .map((s) => `${(s.progress * 100).toFixed(2)},${(50 - (s.mbps / top) * 50).toFixed(2)}`)
      .join(' '));
  }
}

function showBig(value, unit, phase, label) {
  $('bigValue').textContent = value;
  $('bigUnit').textContent = unit;
  $('phase').textContent = label;
  document.querySelector('.trace').dataset.phase = phase;
}

const fmt = (n) => (n >= 100 ? n.toFixed(0) : n.toFixed(1));

// ---------- test ----------
async function runTest() {
  running = true;
  $('start').disabled = true;
  $('start').textContent = 'Testing…';
  $('error').hidden = true;
  setStatus('testing', 'Testing');
  for (const id of ['download', 'upload', 'ping', 'jitter']) $(id).textContent = '–';
  samples.download = [];
  samples.upload = [];
  drawTrace();
  $('progressBar').style.width = '0';
  showBig('–', '', '', 'Finding the nearest server');

  const channel = new Channel();
  channel.onmessage = (msg) => {
    if (msg.kind === 'ping') {
      $('ping').textContent = msg.ms.toFixed(0);
      $('jitter').textContent = msg.jitter.toFixed(1);
      if (msg.server) setStatus('testing', `Testing via Cloudflare ${msg.server}`);
    } else if (msg.kind === 'sample') {
      samples[msg.phase].push(msg);
      drawTrace();
      showBig(fmt(msg.mbps), 'Mbps', msg.phase, msg.phase === 'download' ? 'Downloading' : 'Uploading');
      // download fills the first half of the bar, upload the second
      $('progressBar').style.width = `${(msg.phase === 'download' ? 0 : 50) + msg.progress * 50}%`;
    } else if (msg.kind === 'phaseDone') {
      $(msg.phase).textContent = fmt(msg.mbps);
    }
  };

  try {
    const result = await invoke('run_speedtest', { onProgress: channel });
    showBig(fmt(result.download), 'Mbps', 'download', 'Download speed');
    $('progressBar').style.width = '100%';
    saveResult(result);
  } catch (err) {
    showBig('–', '', '', 'Test stopped');
    $('error').textContent = String(err);
    $('error').hidden = false;
  } finally {
    running = false;
    $('start').disabled = false;
    $('start').textContent = 'Test again';
    $('error').hidden ? idleStatus() : setStatus('error', 'Test failed');
  }
}
$('start').addEventListener('click', runTest);

// ---------- history (stored locally, works offline) ----------
function loadHistory() {
  try { return JSON.parse(localStorage.getItem(HISTORY_KEY)) || []; } catch { return []; }
}
function saveResult(r) {
  const list = [{ ...r, at: Date.now() }, ...loadHistory()].slice(0, HISTORY_MAX);
  try { localStorage.setItem(HISTORY_KEY, JSON.stringify(list)); } catch { /* storage full or blocked */ }
  renderHistory();
}
function renderHistory() {
  const list = loadHistory();
  const dateFmt = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
  $('empty').hidden = list.length > 0;
  $('clear').hidden = list.length === 0;
  $('historyList').replaceChildren(...list.map((r) => {
    const li = document.createElement('li');
    const time = document.createElement('time');
    time.dateTime = new Date(r.at).toISOString();
    time.textContent = dateFmt.format(r.at);
    const cell = (cls, text, label) => {
      const s = document.createElement('span');
      s.className = cls;
      s.textContent = text;
      s.title = label;
      return s;
    };
    li.append(
      time,
      cell('d', `↓ ${fmt(r.download)}`, 'Download, Mbps'),
      cell('u', `↑ ${fmt(r.upload)}`, 'Upload, Mbps'),
      cell('p', `${r.ping.toFixed(0)} ms`, 'Ping'),
    );
    return li;
  }));
}
$('clear').addEventListener('click', () => {
  try { localStorage.removeItem(HISTORY_KEY); } catch { /* ignore */ }
  renderHistory();
});

idleStatus();
renderHistory();
