import { fetchWithDeadline } from '../workspace/request.ts';

const el = (id) => document.getElementById(id);

async function request(path, data, method = 'POST') {
  const response = await fetchWithDeadline(path, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: data && JSON.stringify(data),
  });
  if (!response.ok) throw Object.assign(Error(), { status: response.status });
  return response.status === 204 ? null : response.json();
}

export function companyAccess(words) {
  const share = el('share-company'),
    fields = el('share-fields'),
    details = el('share-options');
  function toggle() {
    fields.disabled = !share.checked;
    fields.hidden = !share.checked;
  }
  share.onchange = toggle;
  toggle();
  let requestID = 0;
  const notice = (id, key) => {
    el(id).textContent = words()[key] || '';
  };
  async function publish() {
    const name = el('share-name').value.trim();
    return request('/api/company/access', {
      name,
      email: el('owner-email').value.trim(),
      password: el('owner-password').value,
    });
  }
  function showOwner(value) {
    const url = value.link.url;
    el('company-link').textContent = url;
    el('company-link').href = url || '#';
    el('company-link').hidden = !url;
    el('share-config').hidden = !value.local || Boolean(url);
    el('remove-link').hidden = !value.local || !url;
    el('invite-person').hidden = !url;
    const select = el('invite-department');
    const previous = select.value;
    select.replaceChildren(...value.departments.map((d) => new Option(d.name, d.id)));
    if ([...select.options].some((o) => o.value === previous)) select.value = previous;
    el('invite-person').querySelector('button').disabled = !value.departments.length;
  }
  async function refresh() {
    const id = ++requestID;
    const response = await fetchWithDeadline('/api/team');
    if (!response.ok) throw Error();
    const value = await response.json();
    if (requestID !== id) return;
    el('personal-agent').hidden = value.hasPersonalAgent;
    el('team-access').hidden = !value.person.owner;
    if (value.person.owner) {
      el('share-config').prepend(details);
      showOwner(value);
    }
  }
  function submit(id, work, statusID) {
    const form = el(id);
    form.onsubmit = async (event) => {
      event.preventDefault();
      const button = form.querySelector('button[type="submit"]');
      if (button.disabled) return;
      button.disabled = true;
      try {
        notice(statusID, '');
        await work(form);
      } catch (e) {
        notice(statusID, e.status === 409 ? 'addressConflict' : e.status === 429 ? 'tryLater' : 'accessError');
      } finally {
        button.disabled = false;
      }
    };
  }
  submit(
    'guest-entry',
    async (form) => {
      const data = Object.fromEntries(new FormData(form));
      const token = location.pathname.split('/')[2];
      if (token) data.token = token;
      await request(token ? '/auth/accept' : '/auth/login', data);
      location.replace('/');
    },
    'guest-status',
  );
  submit(
    'share-config',
    async () => {
      if (!share.checked) return;
      await publish();
      el('owner-password').value = '';
      await refresh();
    },
    'share-status',
  );
  submit(
    'invite-person',
    async (form) => {
      const { url } = await request('/api/team/invitations', Object.fromEntries(new FormData(form)));
      el('invite-result').value = url;
      el('invite-result').hidden = false;
      el('invite-result').select();
    },
    'share-status',
  );
  submit(
    'add-department',
    async (form) => {
      await request('/api/team/departments', Object.fromEntries(new FormData(form)));
      form.reset();
      await refresh();
    },
    'share-status',
  );
  submit('personal-agent', async form => {
    await request('/api/team/agents', Object.fromEntries(new FormData(form)));
    await refresh();
  }, 'personal-status');
  el('remove-link').onclick = async () => {
    if (!window.confirm(words().confirmRemoveLink)) return;
    try {
      await request('/api/company/access', null, 'DELETE');
      el('invite-result').hidden = true;
      await refresh();
    } catch {
      notice('share-status', 'accessError');
    }
  };
  return {
    async check() {
      if (!share.checked) return true;
      const name = el('share-name');
      const address = name.value;
      let message;
      try {
        const response = await fetchWithDeadline('/api/link-name?name=' + encodeURIComponent(address));
        if (!response.ok) throw Error();
        if (!(await response.json()).free) message = words().addressConflict;
      } catch {
        message = words().accessError;
      }
      if (name.value !== address || !share.checked) return false;
      if (!message) return true;
      name.setCustomValidity(message);
      name.reportValidity();
      name.setCustomValidity('');
      return false;
    },
    async finish() {
      if (share.checked) {
        await publish();
        el('owner-password').value = '';
      }
    },
    settings() {
      refresh().catch(() => notice('share-status', 'accessError'));
    },
    guest() {
      const invited = location.pathname.startsWith('/invite/');
      el('guest-name-label').hidden = !invited;
      el('guest-name').disabled = !invited;
      el('guest-password').autocomplete = invited ? 'new-password' : 'current-password';
      el('guest-submit').textContent = words()[invited ? 'joinCompany' : 'signin'];
    },
    async logout() {
      await request('/auth/logout', {});
    },
  };
}
