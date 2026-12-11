const account = document.getElementById('workspace-account');
const menu = document.getElementById('account-menu');
const languages = document.querySelector('.language-picker');
const wizardHeader = document.querySelector('.shell header');

function closeMenu() {
  menu.hidden = true;
  account.setAttribute('aria-expanded', 'false');
}
menu.addEventListener('click', (e) => {
  if (e.target.closest('a')) closeMenu();
});
account.onclick = () => {
  if (!menu.hidden) {
    closeMenu();
    return;
  }
  menu.hidden = false;
  account.setAttribute('aria-expanded', 'true');
};
document.addEventListener('pointerdown', (e) => {
  if (!e.target.closest('.workspace-account')) closeMenu();
});
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && !menu.hidden) {
    closeMenu();
    account.focus();
  }
});

export function showWorkspaceHeader(company, labels) {
  const holder = company ? document.getElementById('settings-pane') : wizardHeader;
  if (languages.parentNode !== holder) holder.append(languages);
  if (!company) {
    closeMenu();
    return;
  }
  account.textContent = Array.from(company.name)[0].toLocaleUpperCase(document.documentElement.lang);
  account.setAttribute('aria-label', labels.account + ' · ' + company.name);
  document.getElementById('company-title').textContent = company.name;
  document.getElementById('game-sections').setAttribute('aria-label', labels.sections);
}
