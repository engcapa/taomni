"""Production phone bundle, browser encryption/IndexedDB, offline and revoke oracle.

Only the orchestration HTTP peer is deterministic; no real provider/approval
or native listener is claimed. No fixture or app action bypasses its UI.
"""
import json
from pathlib import Path
from urllib.parse import urlsplit

from playwright.sync_api import expect


def probe(endpoint, case_dir, browser):
    context = browser.new_context(viewport={'width': 390, 'height': 844}, service_workers='allow')
    page = context.new_page()
    page.set_default_timeout(15000)
    errors, writes = [], []
    snapshots = 0
    revision, reply, question_open, revoked = '1', True, True, False
    page.on('pageerror', lambda error: errors.append(str(error)))

    def orchestration(route):
        nonlocal snapshots, question_open
        path = urlsplit(route.request.url).path
        if route.request.headers.get('authorization') != 'Bearer qa-mobile-fixture-token' or revoked:
            return route.fulfill(status=401, json={'error': 'unauthorized'})
        if path.endswith('/snapshot'):
            snapshots += 1
            return route.fulfill(json={
                'snapshot': {'generation': 'qa-generation', 'watermarkSeq': '3', 'runs': [], 'tasks': [],
                             'questions': [{'id': 'qa-q', 'dispatchId': 'qa-dispatch', 'revision': revision,
                                            'body': 'QA remote question', 'status': 'open' if question_open else 'answered'}],
                             'approvals': [{'id': 'qa-approval', 'taskId': 'qa-task', 'targetId': 'private target',
                                            'state': 'open', 'revision': '1', 'ownerLabel': 'main',
                                            'previewHash': 'qa-preview', 'personOnly': True,
                                            'preview': {'summary': 'QA approval preview'}}]},
                'replyAuthorityEpoch': '1' if reply else '2',
                'deviceCapabilities': {'observe': True, 'reply': reply, 'approve': True, 'operate': False},
            })
        writes.append((path, route.request.post_data_json))
        if path.endswith('/answer') and reply and question_open and route.request.post_data_json.get('replyAuthorityEpoch') == '1':
            question_open = False
            return route.fulfill(json={'accepted': True})
        return route.fulfill(status=403, json={'error': 'capability_denied'})

    context.route('**/api/v1/orchestration/**', orchestration)

    def wait_cipher(previous=None):
        page.wait_for_function("""previous => {
          const key = Object.keys(localStorage).find(k => k.startsWith('orch.reply.v2:'));
          const raw = key && localStorage.getItem(key);
          if (!raw || raw === previous) return false;
          const value = JSON.parse(raw);
          return Array.isArray(value.iv) && value.iv.length === 12 && Array.isArray(value.data) && value.data.length > 16;
        }""", arg=previous)
        return page.evaluate("""() => localStorage.getItem(Object.keys(localStorage).find(k => k.startsWith('orch.reply.v2:')))""")

    def open_panel():
        page.get_by_test_id('mobile-open-orchestration').click()
        expect(page.get_by_test_id('mobile-orchestration-panel')).to_be_visible()

    def cold_offline():
        context.set_offline(True)
        page.reload(wait_until='domcontentloaded')
        expect(page.get_by_test_id('mobile-offline-note')).to_be_visible()
        open_panel()

    def reconnect():
        context.set_offline(False)
        expect(page.get_by_test_id('mobile-connection')).to_have_text('已连接', timeout=25000)

    try:
        page.goto(endpoint, wait_until='networkidle')
        page.get_by_test_id('mobile-first-instance').click()
        page.get_by_test_id('mobile-pair-code').fill('qa-mobile-code')
        page.get_by_test_id('mobile-pair-submit').click()
        expect(page.get_by_test_id('mobile-connection')).to_have_text('已连接', timeout=20000)
        open_panel()
        field = page.get_by_test_id('mobile-orch-draft-qa-q')
        expect(field).to_be_enabled()
        field.fill('QA unsent private answer')
        ciphertext = wait_cipher()
        assert 'QA unsent private answer' not in page.evaluate('JSON.stringify(localStorage)')
        assert page.evaluate("""async () => {
          const request = indexedDB.open('taomni-mobile-drafts', 1);
          const db = await new Promise((resolve, reject) => {
            request.onsuccess = () => resolve(request.result);
            request.onerror = () => reject(request.error);
          });
          const keys = await new Promise((resolve, reject) => {
            const req = db.transaction('keys').objectStore('keys').getAll();
            req.onsuccess = () => resolve(req.result);
            req.onerror = () => reject(req.error);
          });
          db.close();
          return keys.length === 1 && keys[0].extractable === false && keys[0].algorithm.name === 'AES-GCM';
        }"""), 'Browser IndexedDB did not store a non-exportable encryption key'
        page.wait_for_function('!!navigator.serviceWorker.controller')
        assert page.evaluate("""async () => {
          const stores = await Promise.all((await caches.keys()).map(key => caches.open(key)));
          const requests = (await Promise.all(stores.map(store => store.keys()))).flat();
          return requests.every(request => !new URL(request.url).pathname.startsWith('/api/'));
        }""")
        before = snapshots
        cold_offline()
        local = page.get_by_test_id('mobile-orch-local-draft-qa-q')
        expect(local).to_have_value('QA unsent private answer')
        expect(page.get_by_text('QA remote question', exact=True)).to_have_count(0)
        expect(page.get_by_test_id('mobile-orch-allow-qa-approval')).to_have_count(0)
        expect(page.get_by_test_id('mobile-orch-answer-qa-q')).to_have_count(0)
        assert snapshots == before and not writes
        local.fill('QA edited offline')
        wait_cipher(ciphertext)
        assert 'QA edited offline' not in page.evaluate('JSON.stringify(localStorage)')
        page.screenshot(path=str(Path(case_dir) / 'mobile-draft-cold-offline.png'))
        revision = '2'
        reconnect()
        expect(page.get_by_text('沿用草稿', exact=True)).to_be_visible()
        expect(page.get_by_test_id('mobile-orch-draft-qa-q')).to_have_value('QA edited offline')
        expect(page.get_by_test_id('mobile-orch-answer-qa-q')).to_be_disabled()
        assert not writes, 'Reconnecting replayed an answer or approval'
        page.get_by_text('沿用草稿', exact=True).click()
        expect(page.get_by_test_id('mobile-orch-answer-qa-q')).to_be_enabled()
        assert not writes, 'Rebinding a draft must not send it'
        page.get_by_test_id('mobile-orch-answer-qa-q').click()
        expect(page.get_by_test_id('mobile-orch-status')).to_have_text('答复已提交')
        assert writes == [('/api/v1/orchestration/answer', {
            'questionId': 'qa-q', 'dispatchId': 'qa-dispatch', 'revision': '2',
            'expectedGeneration': 'qa-generation', 'replyAuthorityEpoch': '1', 'body': 'QA edited offline',
        })]
        page.wait_for_function("!Object.keys(localStorage).some(k => k.startsWith('orch.reply.v2:'))")

        # A previously permitted draft is fenced when a fresh snapshot removes
        # reply authority; confirmed pairing revocation then persists a local
        # tombstone so a cold start cannot expose the previous pairing at all.
        revision, question_open = '3', True
        page.get_by_test_id('mobile-orch-refresh').click()
        expect(field).to_be_enabled()
        field.fill('QA revoked private draft')
        wait_cipher()
        reply = False
        page.get_by_test_id('mobile-orch-refresh').click()
        expect(field).to_be_disabled()
        expect(field).to_have_value('')
        page.wait_for_function("!Object.keys(localStorage).some(k => k.startsWith('orch.reply.v2:'))")
        revoked = True
        page.get_by_test_id('mobile-orch-refresh').click()
        expect(page.get_by_test_id('mobile-orch-error')).to_contain_text('配对已吊销')
        assert page.evaluate("Object.keys(localStorage).some(k => k.startsWith('orch.reply.revoked.v2:'))")
        context.set_offline(True)
        page.reload(wait_until='domcontentloaded')
        expect(page.get_by_test_id('mobile-offline-note')).to_be_visible()
        expect(page.get_by_test_id('mobile-orch-local-drafts')).to_have_count(0)
        expect(page.get_by_test_id('mobile-orch-allow-qa-approval')).to_have_count(0)
        expect(page.get_by_test_id('mobile-open-orchestration')).to_be_disabled()
        assert len(writes) == 1 and not errors, errors
        receipt = {'passed': True, 'real_browser_crypto': True, 'cold_offline_reload': True,
                   'explicit_rebind_and_post': True, 'reply_and_pairing_revocation': True,
                   'native_listener': False}
        (Path(case_dir) / 'mobile-draft-receipt.json').write_text(json.dumps(receipt, indent=2) + '\n', encoding='utf-8')
    finally:
        context.close()
