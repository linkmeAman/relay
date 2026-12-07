import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name('check_dart_architecture.py')


class DartArchitectureTests(unittest.TestCase):
    def run_checker(self, files, *arguments):
        scratch = Path.cwd() / '.scratch'
        scratch.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=scratch) as tmp:
            lib = Path(tmp) / 'lib'
            lib.mkdir()
            for name, content in files.items():
                path = lib / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding='utf-8')
            return subprocess.run([sys.executable, str(SCRIPT), str(lib), *arguments],
                                  capture_output=True, text=True)

    def assert_finding(self, path, content, rule, *arguments):
        result = self.run_checker({path: content}, *arguments)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertRegex(result.stdout, rf'{path}:\d+: {rule}: \S')
        self.assertEqual(result.stderr, '')
        return result.stdout

    def test_passing_tree(self):
        result = self.run_checker({
            'main.dart': "import 'bridge/generated/api.dart';",
            'app/router/routes.dart': "import '../../bridge/generated/api.dart';",
            'features/chat/data/repository.dart': "import '../../../bridge/generated/api.dart';\n"
                                                  "import 'package:flutter/foundation.dart';",
            'features/chat/application/state.dart': "import '../data/repository.dart';",
            'features/chat/presentation/screens/chat.dart':
                "import '../../application/state.dart';\n"
                "import 'package:flutter/material.dart';\n"
                "import 'package:relay_mobile/core/ui/tokens.dart';\n"
                "import 'package:flutter_riverpod/flutter_riverpod.dart';\n"
                "import 'package:go_router/go_router.dart';\n"
                "import 'dart:async';\n"
                'final padding = EdgeInsets.all(Spacing.small);',
            'core/ui/tokens.dart': 'final c = Color(0xff112233);\n'
                                   'final red = Colors.red;\n'
                                   'final style = TextStyle();\n'
                                   'final space = EdgeInsets.all(8);',
            'core/errors/messages.dart': "import 'package:intl/intl.dart';",
            'services/push.dart': "import '../core/errors/messages.dart';",
        })
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(result.stdout, 'dart architecture OK: 8 files checked\n')

    def test_presentation_data(self):
        self.assert_finding('features/chat/presentation/screens/chat.dart',
                            "import '../../data/repository.dart';", 'presentation-data')

    def test_presentation_bridge(self):
        self.assert_finding('features/chat/presentation/chat.dart',
                            "import '../../../bridge/generated/api.dart';", 'presentation-bridge')

    def test_presentation_services(self):
        self.assert_finding('features/chat/presentation/chat.dart',
                            "import '../../../services/push.dart';", 'presentation-services')

    def test_application_and_data_presentation(self):
        for layer in ('application', 'data'):
            with self.subTest(layer=layer):
                self.assert_finding(f'features/chat/{layer}/state.dart',
                                    "import '../presentation/chat.dart';", 'non-ui-presentation')

    def test_application_and_data_flutter_widgets(self):
        for layer in ('application', 'data'):
            for library in ('material', 'widgets', 'cupertino'):
                with self.subTest(layer=layer, library=library):
                    self.assert_finding(f'features/chat/{layer}/state.dart',
                                        f"import 'package:flutter/{library}.dart';", 'non-ui-flutter')

    def test_cross_feature(self):
        self.assert_finding('features/chat/application/state.dart',
                            "import '../../auth/application/state.dart';", 'cross-feature')

    def test_cross_feature_root_files(self):
        self.assert_finding('features/chat/chat.dart', "import '../auth/auth.dart';", 'cross-feature')

    def test_core_dependencies(self):
        for target in ('features/chat/application/state.dart', 'app/router.dart'):
            with self.subTest(target=target):
                self.assert_finding('core/errors/messages.dart',
                                    f"import '../../{target}';", 'core-dependency')

    def test_services_dependencies(self):
        for target in ('features/chat/data/repository.dart', 'app/router.dart'):
            with self.subTest(target=target):
                self.assert_finding('services/push.dart',
                                    f"import '../{target}';", 'services-dependency')

    def test_bridge_boundary(self):
        for path in ('features/chat/application/state.dart', 'core/engine.dart',
                     'services/engine.dart', 'other.dart', 'features/chat/data.dart'):
            with self.subTest(path=path):
                self.assert_finding(path, "import 'package:relay_mobile/bridge/api.dart';",
                                    'bridge-boundary')

    def test_package_resolution_and_custom_package(self):
        self.assert_finding('features/chat/presentation/chat.dart',
                            "import 'package:relay_mobile/features/chat/data/repository.dart';",
                            'presentation-data')
        self.assert_finding('core/shared.dart',
                            "import 'package:custom_app/core/../features/chat/data/repository.dart';",
                            'core-dependency', '--package', 'custom_app')
        result = self.run_checker({'core/shared.dart':
                                  "import 'package:other_app/features/chat/data/repository.dart';"})
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_banned_packages(self):
        for package in ('get_it', 'flutter_bloc', 'bloc', 'provider', 'http', 'dio',
                        'web_socket_channel'):
            with self.subTest(package=package):
                output = self.assert_finding('core/ui/widget.dart',
                                             f"import 'package:{package}/api.dart';", 'banned-package')
                self.assertIn(package, output)
                self.assertIn('Rust' if package in ('http', 'dio', 'web_socket_channel')
                              else 'ADR-021', output)

    def test_design_tokens(self):
        for code in ('Color(0xff112233)', 'Colors.red', 'TextStyle(fontSize: size)',
                     'EdgeInsets.all(8)', 'EdgeInsets.symmetric(horizontal: 8)',
                     'EdgeInsets.only(top: 4)', 'EdgeInsets.fromLTRB(0, gap, 8, gap)',
                     'EdgeInsets.all(-1.5)', 'EdgeInsets.only(top: .5)',
                     'EdgeInsets.all(1e1)', 'EdgeInsets.all(0x10)'):
            with self.subTest(code=code):
                self.assert_finding('features/chat/presentation/chat.dart',
                                    f'final value = {code};', 'design-token')

    def test_numeric_edge_insets_arguments_only(self):
        result = self.run_checker({'app/theme.dart':
                                  'final a = EdgeInsets.only(top: Spacing.small, bottom: gap);\n'
                                  'final b = EdgeInsets.all(scale(8));\n'
                                  'final c = EdgeInsets.all(Spacing.small * 2);\n'
                                  'final d = EdgeInsets.all(Spacing.steps[1]);'})
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_suppression_requires_reason(self):
        for suffix in ('// governance:allow', '// governance:allow   '):
            with self.subTest(suffix=suffix):
                self.assert_finding('app/theme.dart', f'final c = Colors.red; {suffix}',
                                    'design-token')
        result = self.run_checker({'app/theme.dart':
                                  'final c = Colors.red; // governance:allow brand preview'})
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_suppression_is_same_line_and_design_only(self):
        self.assert_finding('app/theme.dart',
                            '// governance:allow preview\nfinal c = Colors.red;', 'design-token')
        self.assert_finding('core/x.dart',
                            "import 'package:http/http.dart'; // governance:allow test", 'banned-package')
        self.assert_finding('app/theme.dart',
                            'final c = Colors.red; final s = "// governance:allow fake";',
                            'design-token')

    def test_generated_sources_skipped(self):
        result = self.run_checker({
            'bridge/generated/nested/api.dart': "import 'package:http/http.dart'; Colors.red;",
            'features/chat/data/model.g.dart': "import 'package:bloc/bloc.dart'; Colors.red;",
            'core/model.freezed.dart': "import 'package:dio/dio.dart'; Colors.red;",
            'bridge/handwritten.dart': 'final value = 1;',
        })
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(result.stdout, 'dart architecture OK: 1 files checked\n')
        self.assert_finding('bridge/handwritten.dart', 'final c = Colors.red;', 'design-token')

    def test_multiline_imports_and_token_calls(self):
        output = self.assert_finding('features/chat/presentation/chat.dart',
                                     '// header\nimport /* note */\n'
                                     "  'package:relay_mobile/features/chat/data/repository.dart';",
                                     'presentation-data')
        self.assertIn(':2: presentation-data:', output)
        output = self.assert_finding('app/theme.dart',
                                     '// header\nfinal padding = EdgeInsets.only(\n  top: 8,\n);',
                                     'design-token')
        self.assertIn(':2: design-token:', output)

    def test_conditional_imports(self):
        self.assert_finding('core/x.dart', "import 'safe.dart' if (dart.library.io) "
                            "'package:http/http.dart';", 'banned-package')

    def test_exports_cannot_bypass_dependencies(self):
        self.assert_finding('core/x.dart', "export 'package:http/http.dart';", 'banned-package')
        self.assert_finding('features/chat/chat.dart', "export '../auth/auth.dart';", 'cross-feature')

    def test_path_prefixes_are_exact(self):
        self.assert_finding('core/ui_extra/colors.dart', 'final c = Colors.red;', 'design-token')
        self.assert_finding('bridge/generated_extra/api.dart', 'final c = Colors.red;', 'design-token')
        result = self.run_checker({'core/shared.dart': "import '../features_extra/helper.dart';"})
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_comments_and_strings_ignored(self):
        result = self.run_checker({'app/notes.dart': '''// Colors.red; TextStyle();
/* import 'package:http/http.dart';
   /* nested */ Colors.blue; */
final a = "Colors.red; import 'package:bloc/bloc.dart';";
final b = r'EdgeInsets.all(8)';
final c = """TextStyle();
import 'package:dio/dio.dart';""";
final d = r"""Color(0xff112233);""";
'''})
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_deterministic_findings(self):
        result = self.run_checker({'z.dart': '\nColors.red;', 'a.dart': 'TextStyle();'})
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertRegex(result.stdout.splitlines()[0], r'a.dart:1: design-token:')
        self.assertRegex(result.stdout.splitlines()[1], r'z.dart:2: design-token:')

    def test_invalid_directory_and_usage(self):
        for args in ([], [str(SCRIPT / 'missing')], [str(SCRIPT)]):
            with self.subTest(args=args):
                result = subprocess.run([sys.executable, str(SCRIPT), *args],
                                        capture_output=True, text=True)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn('usage:', result.stdout + result.stderr)

    def test_unreadable_source_fails(self):
        with tempfile.TemporaryDirectory(dir=Path.cwd() / '.scratch') as tmp:
            (Path(tmp) / 'bad.dart').write_bytes(b'\xff')
            result = subprocess.run([sys.executable, str(SCRIPT), tmp], capture_output=True, text=True)
            self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
            self.assertIn(':1: read-error:', result.stdout)
            self.assertEqual(result.stderr, '')


if __name__ == '__main__':
    unittest.main()
