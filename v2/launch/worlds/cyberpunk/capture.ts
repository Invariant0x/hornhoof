// Capture the canonical organisation on the shipped map. Run Vite in browser-test mode on port 14687.
import {chromium, type Page} from 'playwright';
import {execFileSync} from 'node:child_process';
import {mkdirSync, mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {ME, serveApi} from '../../../../apps/web/e2e/api';
import {COMPANY_TEMPLATES, DEPARTMENT_TEMPLATES, type CompanyTemplateDept} from '../../../../packages/protocol/src/catalog';
import * as en from '../../../../apps/web/src/i18n/company-templates.en';
import * as ru from '../../../../apps/web/src/i18n/company-templates.ru';

const languages = {en, ru};
const output = join(import.meta.dirname, 'templates');

function organization(departments: readonly CompanyTemplateDept[], lang: keyof typeof languages) {
  const rows = departments.map((department, index) => {
    const role = DEPARTMENT_TEMPLATES.find(t => t.key === department.template)!;
    const total = department.staff.reduce((n, line) => n + line.count, role.teamMembers);
    return {
      id: '00000000-0000-4000-8000-' + String(index + 1).padStart(12, '0'),
      name: department.name || languages[lang].departmentText[department.template].name,
      templateKey: null, roleCode: role.roleCode, about: '', agents: {total, working: 0},
      products: (department.products || []).map((name, i) => ({id: 'p'+index+'-'+i, name})),
      teams: [], people: [], employees: [], roles: [],
    };
  });
  return {
    company: ME.company, people: [], departments: rows,
    orchestrator: {id:'preview-orch', name:lang==='ru'?'Оркестратор':'Orchestrator', model:'',
      effort:null, subscription:null, context:null, program:null, alarm:null, retry:null, failure:null},
    agents: {total:1 + rows.reduce((sum, row) => sum + row.agents.total, 0), working:0},
  };
}

async function mapBounds(page: Page) {
  return page.locator('.hub,.dept').evaluateAll(nodes => {
    const boxes = nodes.map(node => node.getBoundingClientRect());
    const left = Math.min(...boxes.map(r=>r.left)), right = Math.max(...boxes.map(r=>r.right));
    const top = Math.min(...boxes.map(r=>r.top)), bottom = Math.max(...boxes.map(r=>r.bottom));
    const width = Math.min(innerWidth, Math.ceil(Math.max(right-left+50, (bottom-top+42)*1.85)));
    const height = Math.min(innerHeight-110, Math.ceil(width/1.85));
    return {
      x:Math.max(0,Math.min(innerWidth-width,Math.round((left+right-width)/2))),
      y:Math.max(48,Math.min(innerHeight-height-48,Math.round((top+bottom-height)/2))), width,height,
    };
  });
}

async function main() {
  const browser = await chromium.launch();
  const scratch = mkdtempSync(join(tmpdir(), 'hornhoof-map-previews-'));
  try {
    mkdirSync(output,{recursive:true});
    const png = join(scratch, 'capture.png');
    for (const template of [{key:'empty',departments:[]}, ...COMPANY_TEMPLATES]) {
      for (const lang of ['en','ru'] as const) {
        if (template.key==='empty' && lang==='ru') continue;
        const page = await browser.newPage({viewport:{width:1700,height:1050},deviceScaleFactor:1});
        await page.addInitScript(language => {
          localStorage.setItem('hh-lang',language);
          localStorage.setItem('hh-theme','cyberpunk');
        },lang);
        await serveApi(page);
        const org = organization(template.departments,lang);
        await page.route('**/api/org',route=>route.fulfill({json:org}));
        await page.route('**/api/map/layout',route=>route.fulfill({json:{blocks:{}}}));
        await page.goto('http://127.0.0.1:14687/');
        await page.locator('.hub').waitFor();
        await page.waitForFunction(count => document.querySelectorAll('.dept').length===count, org.departments.length);
        await page.evaluate(async () => {
          await document.fonts.ready;
          await new Promise<void>(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done())));
        });
        await page.screenshot({path:png, clip:await mapBounds(page), animations:'disabled'});
        execFileSync('cwebp',['-quiet','-resize','880','0','-q','86',png,'-o',join(output,template.key+'-'+lang+'.webp')]);
        await page.close();
      }
    }
  } finally { await browser.close(); rmSync(scratch,{recursive:true,force:true}); }
}
main().catch(error=>{console.error(error);process.exitCode=1;});
