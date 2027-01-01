"""Derive the reusable archive key from the entire native build recipe."""
import json
import os

from native_build import module_build_options, reusable_cache_key


def main() -> None:
    key = reusable_cache_key(
        platform_key=os.environ["QA_PLATFORM_KEY"],
        arch=os.environ["QA_ARCH"],
        runner=os.environ["QA_RUNNER"],
        profile=os.environ["QA_PROFILE"],
        **module_build_options(json.loads(os.environ["QA_BUILD_CAPABILITIES"])),
    )
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        output.write(f"key={key}\n")


if __name__ == "__main__":
    main()
