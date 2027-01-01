"""Bind native QA downloads to the checked out Release Bundle producer."""
import json, os, subprocess
from pathlib import Path
run = json.loads(Path('release-producer.json').read_bytes())
source = subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip()
if (str(run['id']) != os.environ['RELEASE_RUN'] or run['head_sha'] != source
        or run['path'] != '.github/workflows/release.yml' or run['event'] != 'workflow_dispatch'
        or any(run[key]['full_name'] != os.environ['GITHUB_REPOSITORY'] for key in ('repository', 'head_repository'))):
    raise SystemExit('Release producer does not match the current native QA source')
with open(os.environ['GITHUB_ENV'], 'a', encoding='utf-8') as stream:
    print('QA_FIRST_RELEASE_RUN=' + os.environ['RELEASE_RUN'], file=stream)
    print('QA_FIRST_RELEASE_ROOT=' + str(Path('first-release-input').resolve()), file=stream)
    if os.getenv("PUBLIC_RELEASE_CASES") == "1":
        if run["conclusion"] != "success" or run["status"] != "completed":
            raise SystemExit("Public regressions need a successful signed candidate")
        print("TAOMNI_QA_BROWSER_PUBLIC=1", file=stream)
        print("QA_BROWSER_RELEASE_SHA=" + source, file=stream)
