// Duyarga popup (extension action/browser_action).
//
// Shows the connection state, D state, whether collection is active, and a
// small summary of the last submission (site, kind, time, field type labels,
// file count). It never displays field values or file names, and it only
// renders whitelisted summary fields. One click disables/enables the extension
// (stored in storage.local by the background script), which stops collection
// immediately (architecture §5.8, #28).
(function (root) {
  'use strict';

  const MSG_STATUS = 'duyarga.status';
  const MSG_SET_ENABLED = 'duyarga.set_enabled';

  const FIELD_TYPE_LABELS = Object.freeze({
    password: 'parola',
    email: 'e-posta',
    tel: 'telefon',
    number: 'sayı',
    search: 'arama',
    files: 'dosya',
    text: 'metin',
  });
  const KIND_LABELS = Object.freeze({
    form_submit: 'Form gönderimi',
    xhr_submit: 'Arka plan gönderimi (XHR)',
  });

  function sendRuntimeMessage(runtime, message) {
    return new Promise((resolve, reject) => {
      let settled = false;
      const finish = (fn, value) => {
        if (settled) return;
        settled = true;
        fn(value);
      };
      try {
        const ret = runtime.sendMessage(message, (response) => {
          const err = runtime.lastError;
          if (err) finish(reject, new Error(err.message || String(err)));
          else finish(resolve, response);
        });
        if (ret && typeof ret.then === 'function') {
          ret.then(
            (value) => finish(resolve, value),
            (error) => finish(reject, error),
          );
        }
      } catch (error) {
        finish(reject, error);
      }
    });
  }

  function formatFieldTypes(fieldTypes) {
    if (!Array.isArray(fieldTypes) || fieldTypes.length === 0) return 'Alan yok';
    const labels = [];
    const unknown = [];
    for (const type of fieldTypes) {
      const label = typeof type === 'string' && Object.prototype.hasOwnProperty.call(FIELD_TYPE_LABELS, type)
        ? FIELD_TYPE_LABELS[type]
        : null;
      if (!label) {
        if (unknown.indexOf('diğer') === -1) unknown.push('diğer');
        continue;
      }
      if (labels.indexOf(label) === -1) labels.push(label);
    }
    const parts = labels.concat(unknown);
    const count = fieldTypes.length;
    return `${count} alan: ${parts.join(', ')}`;
  }

  function formatFiles(count) {
    if (typeof count !== 'number' || count <= 0) return 'Dosya yok';
    return `${count} dosya`;
  }

  function formatKind(kind) {
    if (typeof kind === 'string' && Object.prototype.hasOwnProperty.call(KIND_LABELS, kind)) return KIND_LABELS[kind];
    return 'Bilinmeyen';
  }

  function formatTime(observedAt) {
    if (typeof observedAt !== 'string' || !observedAt) return '—';
    const date = new Date(observedAt);
    if (Number.isNaN(date.getTime())) return '—';
    try {
      return date.toLocaleString('tr-TR');
    } catch {
      return observedAt;
    }
  }

  function buildStatusMessage(status) {
    if (!status) return 'Duyarga uygulamasına ulaşılamadı. Toplama kapalı.';
    if (status.enabled === false) return 'Eklenti devre dışı. İçerik bilgisi toplanmıyor.';
    if (!status.connected) return 'Yerel uygulamaya bağlanılamadı. Bağlantı kurulunca toplama başlar.';
    if (status.d_enabled !== true) return 'D izleme kapalı. Toplama yapılmıyor.';
    if (status.collect !== true) return 'Bu tarayıcı için eklenti uygulamada devre dışı. Toplama yapılmıyor.';
    return 'Gönderim türleri toplanıyor.';
  }

  /**
   * Renders the given status into the popup DOM. Only whitelisted summary
   * fields are read; anything else in `last_submission` is ignored.
   */
  function renderStatus(doc, status) {
    const setText = (id, text) => {
      const el = doc.getElementById(id);
      if (el) el.textContent = text;
    };
    const enabled = !status || status.enabled !== false;
    const connection = !status ? 'Bilinmiyor' : status.connected ? 'Bağlı' : 'Bağlı değil';
    const dState = !status || !status.connected ? 'Bilinmiyor' : status.d_enabled === true ? 'Açık' : 'Kapalı';
    const collect = status && status.collect === true ? 'Açık' : 'Kapalı';
    setText('connection', connection);
    setText('d-state', dState);
    setText('collect-state', collect);
    setText('status-message', buildStatusMessage(status));

    const toggle = doc.getElementById('toggle');
    if (toggle) {
      toggle.textContent = enabled ? 'Eklentiyi devre dışı bırak' : 'Eklentiyi etkinleştir';
      toggle.dataset.enabled = enabled ? 'true' : 'false';
    }

    const summary = status && status.last_submission && typeof status.last_submission === 'object'
      ? status.last_submission
      : null;
    const lastList = doc.getElementById('last');
    const lastEmpty = doc.getElementById('last-empty');
    if (!summary) {
      if (lastList) lastList.hidden = true;
      if (lastEmpty) lastEmpty.hidden = false;
      return;
    }
    if (lastList) lastList.hidden = false;
    if (lastEmpty) lastEmpty.hidden = true;
    setText('last-host', typeof summary.site_host === 'string' && summary.site_host ? summary.site_host : '—');
    setText('last-kind', formatKind(summary.kind));
    setText('last-time', formatTime(summary.observed_at));
    setText('last-fields', formatFieldTypes(summary.field_types));
    setText('last-files', formatFiles(summary.file_count));
    const resultRow = doc.getElementById('last-result-row');
    const resultEl = doc.getElementById('last-result');
    if (summary.ok === false) {
      if (resultRow) resultRow.hidden = false;
      const code = typeof summary.error_code === 'string' && summary.error_code ? summary.error_code : 'HATA';
      if (resultEl) resultEl.textContent = `Gönderilemedi (${code})`;
    } else {
      if (resultRow) resultRow.hidden = true;
      if (resultEl) resultEl.textContent = '';
    }
  }

  function mount(doc, runtime) {
    let currentStatus = null;
    let pending = false;
    const toggle = doc.getElementById('toggle');

    async function refresh() {
      try {
        const response = await sendRuntimeMessage(runtime, { type: MSG_STATUS });
        currentStatus = response && typeof response === 'object' ? response : null;
      } catch {
        currentStatus = null;
      }
      renderStatus(doc, currentStatus);
    }

    async function onToggle() {
      if (pending) return;
      pending = true;
      if (toggle) toggle.disabled = true;
      const enabledNow = !currentStatus || currentStatus.enabled !== false;
      try {
        const response = await sendRuntimeMessage(runtime, { type: MSG_SET_ENABLED, enabled: !enabledNow });
        currentStatus = response && typeof response === 'object' ? response : null;
        renderStatus(doc, currentStatus);
      } catch {
        const msg = doc.getElementById('status-message');
        if (msg) msg.textContent = 'İşlem uygulanamadı. Lütfen tekrar deneyin.';
      } finally {
        pending = false;
        if (toggle) toggle.disabled = false;
      }
    }

    if (toggle) toggle.addEventListener('click', onToggle);
    renderStatus(doc, null);
    const ready = refresh();
    return { ready, refresh, onToggle };
  }

  const api = {
    FIELD_TYPE_LABELS,
    KIND_LABELS,
    formatFieldTypes,
    formatFiles,
    formatKind,
    formatTime,
    buildStatusMessage,
    renderStatus,
    sendRuntimeMessage,
    mount,
  };

  if (typeof root !== 'undefined' && root) {
    root.DuyargaPopup = api;
  }

  if (
    root &&
    root.document &&
    !root.__duyargaPopupMounted &&
    root.chrome &&
    root.chrome.runtime &&
    typeof root.chrome.runtime.sendMessage === 'function' &&
    root.document.getElementById &&
    root.document.getElementById('toggle')
  ) {
    root.__duyargaPopupMounted = true;
    const start = () => {
      api.instance = mount(root.document, root.chrome.runtime);
    };
    if (root.document.readyState === 'loading') {
      root.document.addEventListener('DOMContentLoaded', start, { once: true });
    } else {
      start();
    }
  }
})(typeof globalThis !== 'undefined' ? globalThis : this);
