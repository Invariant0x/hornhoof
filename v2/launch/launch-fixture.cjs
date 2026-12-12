const { test: base, expect } = require('@playwright/test');
const { execFileSync } = require('node:child_process');

const docker = (...args) => execFileSync('docker',args,{encoding:'utf8'}).trim();
const test = base.extend({
  previewWorld: ['egypt',{option:true}],
  project: async ({request,previewWorld},use) => {
    const image = process.env.HORNHOOF_TEST_IMAGE;
    const testKeys = JSON.stringify(Object.fromEntries(['codex','kimi','custom_api','local_model','glm'].map(id=>[id,Buffer.alloc(32,42).toString('base64')])));
    if (!image) throw new Error('Set HORNHOOF_TEST_IMAGE to the release image on a disposable Docker engine.');
    const id = docker('run','-d','--pull=never','--read-only','--cap-drop','ALL','--security-opt','no-new-privileges',
      '-e','HORNHOOF_PREVIEW_WORLD='+previewWorld,'-e','HORNHOOF_PROFILE_PUBLIC_KEYS='+testKeys,'--memory','128m','--pids-limit','64','--ulimit','fsize=1073741824:1073741824','-e','HORNHOOF_DISK_BYTES=1073741824',
      '--mount','type=volume,dst=/data','-p','127.0.0.1::8080',image);
    try {
      const url = 'http://' + docker('port',id,'8080/tcp') + '/';
      await expect.poll(async () => (await request.get(url+'api/health').catch(() => null))?.status()).toBe(200);
      await use({id,url});
    } finally { docker('rm','-fv',id); }
  },
  companyURL: async ({project},use) => { await use(project.url); },
});

module.exports = {test,expect,docker};
