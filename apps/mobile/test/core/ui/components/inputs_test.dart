import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:relay/core/ui/components/relay_search_field.dart';
import 'package:relay/core/ui/components/relay_text_field.dart';
import 'package:relay/core/ui/tokens/relay_radius.dart';

import 'harness.dart';

EditableText _editable(WidgetTester tester) =>
    tester.widget<EditableText>(find.byType(EditableText));

void main() {
  group('RelayTextField', () {
    testWidgets('is filled, outlined at radius md, 56 dp at least', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(
          RelayTextField(label: 'Email', controller: TextEditingController()),
        ),
      );
      expect(
        tester.getSize(find.byType(TextField)).height,
        greaterThanOrEqualTo(56),
      );
      final theme = Theme.of(tester.element(find.byType(TextField)));
      final scheme = theme.colorScheme;
      final inputs = theme.inputDecorationTheme;
      expect(inputs.filled, isTrue);
      expect(inputs.fillColor, scheme.surfaceContainerLowest);
      final enabled = inputs.enabledBorder! as OutlineInputBorder;
      expect(enabled.borderSide, BorderSide(color: scheme.outline));
      expect(enabled.borderRadius, BorderRadius.circular(RelayRadius.md));
      final focused = inputs.focusedBorder! as OutlineInputBorder;
      expect(focused.borderSide, BorderSide(color: scheme.primary, width: 2));
      final error = inputs.errorBorder! as OutlineInputBorder;
      expect(error.borderSide, BorderSide(color: scheme.error, width: 2));
    });

    testWidgets('the label floats and the hint shows once focused', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(
          RelayTextField(
            label: 'Handle',
            hint: 'asha',
            controller: TextEditingController(),
          ),
        ),
      );
      expect(find.text('Handle'), findsOneWidget);
      await tester.tap(find.byType(TextField));
      await tester.pumpAndSettle();
      expect(find.text('asha'), findsOneWidget);
    });

    testWidgets('passes the new parameters to the field', (tester) async {
      await tester.pumpWidget(
        harness(
          RelayTextField(
            label: 'Bio',
            controller: TextEditingController(),
            minLines: 3,
            maxLines: 5,
            autofocus: true,
            textCapitalization: TextCapitalization.sentences,
          ),
        ),
      );
      await tester.pump();
      final editable = _editable(tester);
      expect(editable.minLines, 3);
      expect(editable.maxLines, 5);
      expect(editable.textCapitalization, TextCapitalization.sentences);
      expect(editable.focusNode.hasFocus, isTrue, reason: 'autofocus');
    });

    testWidgets('multiline grows taller than a single line', (tester) async {
      await tester.pumpWidget(
        harness(
          Column(
            children: [
              RelayTextField(
                key: const Key('single'),
                label: 'Name',
                controller: TextEditingController(),
              ),
              RelayTextField(
                key: const Key('multi'),
                label: 'Bio',
                minLines: 4,
                maxLines: null,
                controller: TextEditingController(),
              ),
            ],
          ),
        ),
      );
      expect(
        tester.getSize(find.byKey(const Key('multi'))).height,
        greaterThan(tester.getSize(find.byKey(const Key('single'))).height),
      );
    });

    testWidgets('maxLength limits input without a counter by default', (
      tester,
    ) async {
      final controller = TextEditingController();
      await tester.pumpWidget(
        harness(
          RelayTextField(label: 'Code', controller: controller, maxLength: 6),
        ),
      );
      await tester.enterText(find.byType(TextField), '1234567890');
      await tester.pump();
      expect(controller.text, '123456');
      expect(find.text('6/6'), findsNothing);
    });

    testWidgets('showCounter shows the n/max counter', (tester) async {
      await tester.pumpWidget(
        harness(
          RelayTextField(
            label: 'Name',
            controller: TextEditingController(text: 'ab'),
            maxLength: 20,
            showCounter: true,
          ),
        ),
      );
      expect(find.text('2/20'), findsOneWidget);
    });

    testWidgets('shows the suffix, e.g. a paste button', (tester) async {
      await tester.pumpWidget(
        harness(
          RelayTextField(
            label: 'Code',
            controller: TextEditingController(),
            suffix: IconButton(
              tooltip: 'Paste',
              icon: const Icon(Icons.content_paste_rounded),
              onPressed: noop,
            ),
          ),
        ),
      );
      expect(find.byTooltip('Paste'), findsOneWidget);
    });

    testWidgets('the helper shows until an error replaces it', (tester) async {
      Widget field(String? error) => RelayTextField(
        label: 'Handle',
        helper: '3 to 20 letters',
        error: error,
        controller: TextEditingController(),
      );
      await tester.pumpWidget(harness(field(null)));
      expect(find.text('3 to 20 letters'), findsOneWidget);
      expect(find.byIcon(Icons.error_rounded), findsNothing);

      await tester.pumpWidget(harness(field('That handle is taken')));
      expect(find.text('That handle is taken'), findsOneWidget);
      // The field stays the same one, so Flutter fades the helper out.
      await tester.pumpAndSettle();
      expect(find.text('3 to 20 letters'), findsNothing);
      expect(find.text('That handle is taken'), findsOneWidget);
    });

    testWidgets('only an error asks for more room when scrolled into view', (
      tester,
    ) async {
      EdgeInsets room() =>
          tester.widget<TextField>(find.byType(TextField)).scrollPadding;
      Widget field(String? error) => RelayTextField(
        label: 'Handle',
        error: error,
        controller: TextEditingController(),
      );
      await tester.pumpWidget(harness(field(null)));
      expect(room(), const TextField().scrollPadding);

      await tester.pumpWidget(harness(field('That handle is taken')));
      expect(
        room().bottom,
        greaterThan(const TextField().scrollPadding.bottom),
      );
    });

    group('the scroll to the focused field on a new error', () {
      late ScrollController scroll;
      late List<FocusNode> focus;
      late List<TextEditingController> text;

      setUp(() {
        scroll = ScrollController();
        focus = [FocusNode(), FocusNode()];
        text = [TextEditingController(), TextEditingController()];
      });
      tearDown(() {
        scroll.dispose();
        for (final item in [...focus, ...text]) {
          item.dispose();
        }
      });

      /// Two fields in a 200 dp high page; [gap] dp between them.
      Widget page({String? first, String? second, double gap = 0}) => harness(
        scroll: false,
        Align(
          alignment: Alignment.topCenter,
          child: SizedBox(
            height: 200,
            child: SingleChildScrollView(
              controller: scroll,
              child: Column(
                children: [
                  const SizedBox(height: 90),
                  for (final (i, error) in [first, second].indexed) ...[
                    if (i == 1) SizedBox(height: gap),
                    RelayTextField(
                      label: 'Field $i',
                      controller: text[i],
                      focusNode: focus[i],
                      error: error,
                    ),
                  ],
                  const SizedBox(height: 600),
                ],
              ),
            ),
          ),
        ),
      );

      testWidgets('happens once for two errors at the same time', (
        tester,
      ) async {
        await tester.pumpWidget(page());
        focus[1].requestFocus();
        await tester.pumpAndSettle();
        var moves = 0;
        scroll.addListener(() => moves++);
        await tester.pumpWidget(page(first: 'Wrong', second: 'Wrong'));
        await tester.pumpAndSettle();
        expect(moves, 1);
        expect(tester.getRect(find.text('Wrong').last).bottom, lessThan(200.1));

        // The user scrolls away; the same errors never pull the page back.
        scroll.jumpTo(300);
        await tester.pumpWidget(page(first: 'Wrong', second: 'Wrong'));
        await tester.pumpAndSettle();
        expect(scroll.offset, 300);
      });

      testWidgets('is dropped when the focus has moved on', (tester) async {
        await tester.pumpWidget(page(gap: 400));
        focus[0].requestFocus();
        await tester.pumpAndSettle();
        final before = scroll.offset;
        // Runs in the same frame, before the field's own callback.
        WidgetsBinding.instance.addPostFrameCallback((_) {
          focus[1].requestFocus();
          FocusManager.instance.applyFocusChangesIfNeeded();
        });
        await tester.pumpWidget(page(first: 'Wrong', gap: 400));
        expect(scroll.offset, before);
      });

      testWidgets('is dropped when the field is gone', (tester) async {
        var error = false;
        var gone = false;
        late StateSetter update;
        await tester.pumpWidget(
          harness(
            scroll: false,
            Align(
              alignment: Alignment.topCenter,
              child: SizedBox(
                height: 200,
                child: SingleChildScrollView(
                  controller: scroll,
                  child: StatefulBuilder(
                    builder: (context, setState) {
                      update = setState;
                      return Column(
                        children: [
                          const SizedBox(height: 60),
                          if (!gone)
                            RelayTextField(
                              key: const ValueKey('gone'),
                              label: 'Field 0',
                              controller: text[0],
                              error: error ? 'Wrong' : null,
                            ),
                          RelayTextField(
                            key: const ValueKey('focused'),
                            label: 'Field 1',
                            controller: text[1],
                            focusNode: focus[1],
                          ),
                          const SizedBox(height: 600),
                        ],
                      );
                    },
                  ),
                ),
              ),
            ),
          ),
        );
        focus[1].requestFocus();
        await tester.pumpAndSettle();
        final before = scroll.offset;

        // In the frame that shows the error, the field is removed after layout
        // and before the correction it has queued.
        WidgetsBinding.instance.addPostFrameCallback((_) {
          update(() => gone = true);
          tester.binding.buildOwner!
            ..buildScope(tester.binding.rootElement!)
            ..finalizeTree();
          expect(find.text('Field 0'), findsNothing);
          expect(focus[1].hasPrimaryFocus, isTrue);
          tester.binding.rootPipelineOwner.flushLayout();
          // Now only a scroll could show the focused field whole.
          scroll.jumpTo(100);
        });
        update(() => error = true);
        await tester.pump();
        expect(tester.takeException(), isNull);
        expect(scroll.offset, 100, reason: 'was $before');
      });

      testWidgets('is dropped while the user drags', (tester) async {
        await tester.pumpWidget(page());
        focus[1].requestFocus();
        await tester.pumpAndSettle();
        final drag = await tester.startGesture(const Offset(400, 20));
        await drag.moveBy(const Offset(0, -30));
        await drag.moveBy(const Offset(0, -270));
        await tester.pump();
        final held = scroll.offset;
        expect(held, greaterThan(200));
        expect(focus[1].hasFocus, isTrue);
        await tester.pumpWidget(page(first: 'Wrong'));
        await tester.pump(const Duration(milliseconds: 200));
        expect(scroll.offset, held);
        await drag.up();
      });
    });

    testWidgets('an error is an icon plus text, never color alone', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      await tester.pumpWidget(
        harness(
          RelayTextField(
            label: 'Handle',
            error: 'That handle is taken',
            controller: TextEditingController(),
          ),
        ),
      );
      final scheme = schemeOf(tester, find.byType(TextField));
      final icon = tester.widget<Icon>(find.byIcon(Icons.error_rounded));
      expect(icon.size, 16);
      expect(icon.color, scheme.error);
      expect(tester.getSize(find.byIcon(Icons.error_rounded)).height, 16);

      final text = tester.widget<Text>(find.text('That handle is taken'));
      expect(text.style?.color, scheme.error);
      final iconBox = tester.getRect(find.byIcon(Icons.error_rounded));
      final textBox = tester.getRect(find.text('That handle is taken'));
      expect(iconBox.right, lessThanOrEqualTo(textBox.left));
      expect(
        iconBox.top,
        greaterThanOrEqualTo(tester.getRect(find.byType(TextField)).bottom),
        reason: 'the error row sits under the field',
      );

      final decorator = tester.widget<InputDecorator>(
        find.byType(InputDecorator),
      );
      expect(decorator.decoration.error, isNotNull, reason: 'error border');

      expect(
        tester.getSemantics(find.text('That handle is taken')),
        isSemantics(isLiveRegion: true),
      );
      semantics.dispose();
    });

    group('password', () {
      Widget password({bool enabled = true, Widget? suffix}) => RelayTextField(
        label: 'Password',
        obscureText: true,
        enabled: enabled,
        suffix: suffix,
        showPasswordLabel: 'Show password',
        hidePasswordLabel: 'Hide password',
        controller: TextEditingController(text: 'secret'),
      );

      testWidgets('the toggle names its action and reveals the text', (
        tester,
      ) async {
        await tester.pumpWidget(harness(password()));
        expect(_editable(tester).obscureText, isTrue);
        expect(find.byTooltip('Show password'), findsOneWidget);
        expect(find.byIcon(Icons.visibility_rounded), findsOneWidget);

        await tester.tap(find.byTooltip('Show password'));
        await tester.pump();
        expect(_editable(tester).obscureText, isFalse);
        expect(find.byTooltip('Hide password'), findsOneWidget);
        expect(find.byIcon(Icons.visibility_off_rounded), findsOneWidget);

        await tester.tap(find.byTooltip('Hide password'));
        await tester.pump();
        expect(_editable(tester).obscureText, isTrue);
      });

      testWidgets('the keyboard never corrects or learns it, even when shown', (
        tester,
      ) async {
        await tester.pumpWidget(harness(password()));

        void expectProtected() {
          final editable = _editable(tester);
          expect(editable.autocorrect, isFalse);
          expect(editable.enableSuggestions, isFalse);
          expect(editable.smartDashesType, SmartDashesType.disabled);
          expect(editable.smartQuotesType, SmartQuotesType.disabled);
          expect(editable.enableIMEPersonalizedLearning, isFalse);
        }

        expectProtected();
        await tester.tap(find.byTooltip('Show password'));
        await tester.pump();
        expect(_editable(tester).obscureText, isFalse);
        expectProtected();
      });

      testWidgets('the toggle is a 48 dp target (UID-008)', (tester) async {
        await tester.pumpWidget(harness(password()));
        final size = tester.getSize(
          find.ancestor(
            of: find.byIcon(Icons.visibility_rounded),
            matching: find.byType(IconButton),
          ),
        );
        expect(size.width, greaterThanOrEqualTo(48));
        expect(size.height, greaterThanOrEqualTo(48));
      });

      testWidgets('stays one line and replaces any suffix', (tester) async {
        await tester.pumpWidget(
          harness(password(suffix: const Icon(Icons.content_paste_rounded))),
        );
        expect(_editable(tester).maxLines, 1);
        expect(find.byIcon(Icons.content_paste_rounded), findsNothing);
      });

      testWidgets('a disabled field disables the toggle', (tester) async {
        await tester.pumpWidget(harness(password(enabled: false)));
        final toggle = tester.widget<IconButton>(
          find.ancestor(
            of: find.byIcon(Icons.visibility_rounded),
            matching: find.byType(IconButton),
          ),
        );
        expect(toggle.onPressed, isNull);
      });
    });

    testWidgets('exactText disables correction and suggestions', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(
          RelayTextField(
            label: 'Handle',
            controller: TextEditingController(),
            exactText: true,
          ),
        ),
      );
      final editable = _editable(tester);
      expect(editable.autocorrect, isFalse);
      expect(editable.enableSuggestions, isFalse);
      expect(editable.smartDashesType, SmartDashesType.disabled);
      expect(editable.smartQuotesType, SmartQuotesType.disabled);
      expect(editable.enableIMEPersonalizedLearning, isTrue);
    });

    testWidgets('exactText keeps the email and url keyboards', (tester) async {
      for (final keyboardType in [
        TextInputType.emailAddress,
        TextInputType.url,
      ]) {
        await tester.pumpWidget(
          harness(
            RelayTextField(
              label: 'Address',
              controller: TextEditingController(),
              exactText: true,
              keyboardType: keyboardType,
            ),
          ),
        );
        final editable = _editable(tester);
        expect(editable.autocorrect, isFalse);
        expect(editable.smartDashesType, SmartDashesType.disabled);
        expect(editable.smartQuotesType, SmartQuotesType.disabled);
        expect(editable.enableSuggestions, isTrue);
        expect(editable.keyboardType, keyboardType);
      }
    });

    testWidgets('a normal field keeps autocorrect and suggestions on', (
      tester,
    ) async {
      await tester.pumpWidget(
        harness(
          RelayTextField(label: 'Bio', controller: TextEditingController()),
        ),
      );
      final editable = _editable(tester);
      expect(editable.autocorrect, isTrue);
      expect(editable.enableSuggestions, isTrue);
      expect(editable.smartDashesType, SmartDashesType.enabled);
      expect(editable.smartQuotesType, SmartQuotesType.enabled);
      expect(editable.enableIMEPersonalizedLearning, isTrue);
    });

    testWidgets('fits at 200% text scale on a small phone (UID-011)', (
      tester,
    ) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          Padding(
            padding: const EdgeInsets.all(24),
            child: Column(
              children: [
                RelayTextField(
                  label: 'Email address',
                  hint: 'you@example.com',
                  helper: 'We send a code to this address to confirm it',
                  controller: TextEditingController(),
                ),
                RelayTextField(
                  label: 'Handle',
                  error: 'That handle is already taken, try another one',
                  controller: TextEditingController(text: 'asha'),
                ),
                RelayTextField(
                  label: 'Password',
                  obscureText: true,
                  showPasswordLabel: 'Show password',
                  hidePasswordLabel: 'Hide password',
                  controller: TextEditingController(text: 'secret'),
                ),
              ],
            ),
          ),
        ),
      );
      expect(tester.takeException(), isNull);
    });
  });

  group('RelaySearchField', () {
    Widget search(
      TextEditingController controller, {
      String? prefixText,
      ValueChanged<String>? onChanged,
      ValueChanged<String>? onSubmitted,
      bool enabled = true,
      bool autofocus = true,
    }) {
      return Padding(
        padding: const EdgeInsets.all(16),
        child: RelaySearchField(
          controller: controller,
          hint: 'Search by handle',
          prefixText: prefixText,
          onChanged: onChanged,
          onSubmitted: onSubmitted,
          enabled: enabled,
          autofocus: autofocus,
        ),
      );
    }

    testWidgets('a 48 dp pill with a search icon and high fill', (
      tester,
    ) async {
      await tester.pumpWidget(harness(search(TextEditingController())));
      expect(tester.getSize(find.byType(TextField)).height, 48);
      expect(find.byIcon(Icons.search_rounded), findsOneWidget);
      expect(find.text('Search by handle'), findsOneWidget);
      final scheme = schemeOf(tester, find.byType(TextField));
      final decoration = tester
          .widget<TextField>(find.byType(TextField))
          .decoration!;
      expect(decoration.fillColor, scheme.surfaceContainerHigh);
      final border = decoration.enabledBorder! as OutlineInputBorder;
      expect(border.borderRadius, BorderRadius.circular(RelayRadius.pill));
    });

    testWidgets('autofocuses by default', (tester) async {
      await tester.pumpWidget(harness(search(TextEditingController())));
      await tester.pump();
      expect(_editable(tester).focusNode.hasFocus, isTrue);

      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(
        harness(search(TextEditingController(), autofocus: false)),
      );
      await tester.pump();
      expect(_editable(tester).focusNode.hasFocus, isFalse);
    });

    testWidgets('shows the @ prefix', (tester) async {
      await tester.pumpWidget(
        harness(search(TextEditingController(), prefixText: '@')),
      );
      await tester.pump();
      expect(find.text('@'), findsOneWidget);
    });

    testWidgets('the clear button appears only with text', (tester) async {
      final controller = TextEditingController();
      final changes = <String>[];
      await tester.pumpWidget(
        harness(search(controller, onChanged: changes.add)),
      );
      expect(find.byTooltip('Clear'), findsNothing);

      await tester.enterText(find.byType(TextField), 'asha');
      await tester.pump();
      expect(changes.last, 'asha');
      expect(find.byTooltip('Clear'), findsOneWidget);
      final clear = tester.getSize(
        find.ancestor(
          of: find.byIcon(Icons.close_rounded),
          matching: find.byType(IconButton),
        ),
      );
      expect(clear.width, greaterThanOrEqualTo(48));
      expect(clear.height, greaterThanOrEqualTo(48));

      await tester.tap(find.byTooltip('Clear'));
      await tester.pump();
      expect(controller.text, isEmpty);
      expect(changes.last, isEmpty);
      expect(find.byTooltip('Clear'), findsNothing);
    });

    testWidgets('follows text set from outside', (tester) async {
      final controller = TextEditingController();
      await tester.pumpWidget(harness(search(controller)));
      controller.text = 'ben';
      await tester.pump();
      expect(find.byTooltip('Clear'), findsOneWidget);
    });

    testWidgets('submits with the search action', (tester) async {
      String? submitted;
      await tester.pumpWidget(
        harness(
          search(
            TextEditingController(),
            onSubmitted: (value) => submitted = value,
          ),
        ),
      );
      expect(_editable(tester).textInputAction, TextInputAction.search);
      await tester.enterText(find.byType(TextField), 'asha');
      await tester.testTextInput.receiveAction(TextInputAction.search);
      expect(submitted, 'asha');
    });

    testWidgets('fits at 200% text scale (UID-011)', (tester) async {
      usePhone(tester);
      await tester.pumpWidget(
        harness(
          textScaler: doubleText,
          search(TextEditingController(text: 'asha_wonder'), prefixText: '@'),
        ),
      );
      await tester.pump();
      expect(tester.takeException(), isNull);
      expect(
        tester.getSize(find.byType(TextField)).height,
        greaterThanOrEqualTo(48),
      );
    });

    testWidgets('disables text input, focus and clear button when disabled', (
      tester,
    ) async {
      final controller = TextEditingController(text: 'asha');
      await tester.pumpWidget(harness(search(controller, enabled: false)));
      await tester.pump();

      expect(tester.widget<TextField>(find.byType(TextField)).enabled, isFalse);
      expect(_editable(tester).focusNode.hasFocus, isFalse);
      await tester.tap(find.byTooltip('Clear'), warnIfMissed: false);
      await tester.pump();
      expect(controller.text, 'asha');
    });
  });
}
