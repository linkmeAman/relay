import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_dialog.dart';
import '../../../../core/ui/components/relay_icon_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../application/taste_access_controller.dart';
import '../../application/taste_result.dart';
import '../../application/taste_unsaved.dart';
import '../../domain/adult_check.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import '../widgets/profile_fields.dart';
import '../widgets/taste_actions.dart';
import '../widgets/taste_check.dart';
import '../widgets/taste_gate.dart';

enum _Step { consent, birthDate, about }

/// Joining in three steps on one route; Back goes one step back (ADR-064).
class TasteJoinScreen extends ConsumerWidget {
  const TasteJoinScreen({super.key, this.topBanner});

  final Widget? topBanner;

  @override
  Widget build(BuildContext context, WidgetRef ref) => _Steps(
    // What one account typed or agreed to never counts for another one.
    key: ValueKey(ref.watch(tasteAccountProvider)),
    topBanner: topBanner,
  );
}

class _Steps extends ConsumerStatefulWidget {
  const _Steps({super.key, required this.topBanner});

  final Widget? topBanner;

  @override
  ConsumerState<_Steps> createState() => _StepsState();
}

class _StepsState extends ConsumerState<_Steps> {
  /// Emptied as soon as the age is known.
  final _birthDate = TextEditingController();
  final _draft = ProfileDraft();
  _Step _step = _Step.consent;
  bool _agreed = false;
  bool _adult = false;
  bool _introductions = false;

  /// Whether this step was tried, so that it shows what is missing.
  bool _tried = false;

  @override
  void dispose() {
    _birthDate.dispose();
    _draft.dispose();
    super.dispose();
  }

  void _go(_Step step) => setState(() {
    _step = step;
    _tried = false;
  });

  /// A known age is not asked again.
  void _back() =>
      _go(_step == _Step.about && !_adult ? _Step.birthDate : _Step.consent);

  void _next() {
    switch (_step) {
      case _Step.consent:
        if (!_agreed) return setState(() => _tried = true);
        _go(_adult ? _Step.about : _Step.birthDate);
      case _Step.birthDate:
        _checkAge();
      case _Step.about:
        _join();
    }
  }

  bool? _isAdult() => isAdult(_birthDate.text, ref.read(tasteClockProvider)());

  Future<void> _checkAge() async {
    final adult = _isAdult();
    if (adult == null) return setState(() => _tried = true);
    if (!adult) {
      final l10n = AppLocalizations.of(context);
      final right = await RelayDialog.confirm(
        context,
        title: l10n.tasteBirthConfirmTitle,
        body: l10n.tasteBirthConfirmBody,
        confirmLabel: l10n.tasteBirthConfirm,
        cancelLabel: l10n.tasteBirthChange,
      );
      if (!right || !mounted) return;
    }
    _birthDate.clear();
    if (adult) {
      _adult = true;
      return _go(_Step.about);
    }
    ref.read(tasteAccessProvider.notifier).refuse();
    context.goNamed(TasteRoutes.hubName);
  }

  Future<void> _chooseBirthDate() async {
    final now = ref.read(tasteClockProvider)();
    final chosen = await showDatePicker(
      context: context,
      initialDate: null,
      firstDate: DateTime(1900),
      lastDate: DateTime(now.year, now.month, now.day),
      currentDate: DateTime(now.year, now.month, now.day),
      initialDatePickerMode: DatePickerMode.year,
    );
    if (!mounted || chosen == null) return;
    setState(() {
      _birthDate.text =
          '${chosen.day.toString().padLeft(2, '0')} '
          '${chosen.month.toString().padLeft(2, '0')} ${chosen.year}';
    });
  }

  Future<void> _join() async {
    final profile = _draft.read();
    if (profile == null) return setState(() => _tried = true);
    final result = await ref
        .read(tasteAccessProvider.notifier)
        .join(profile: profile, introductions: _introductions);
    if (!mounted) return;
    // Also after `stale`: nothing was stored, and what was typed stays.
    if (result is! TasteDone) return showTasteFailure(context, result);
    context.goNamed(TasteRoutes.hubName);
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return TasteGate<TasteNewcomer>(
      title: l10n.tasteJoinTitle,
      topBanner: widget.topBanner,
      builder: (context, _, joining) => PopScope(
        canPop: _step == _Step.consent,
        onPopInvokedWithResult: (popped, _) {
          if (!popped && !joining) _back();
        },
        child: RelayScaffold(
          // Each step begins at its top.
          key: ValueKey(_step),
          title: l10n.tasteJoinTitle,
          topBanner: widget.topBanner,
          bottomBar: RelayButton(
            label: _step == _Step.about
                ? l10n.tasteJoinAction
                : l10n.tasteContinue,
            size: RelayButtonSize.large,
            expand: true,
            loading: joining,
            onPressed: _next,
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: switch (_step) {
              _Step.consent => _consent(l10n),
              _Step.birthDate => _askBirthDate(l10n),
              _Step.about => _about(l10n),
            },
          ),
        ),
      ),
    );
  }

  Widget _heading(String text) => Semantics(
    header: true,
    child: Text(text, style: Theme.of(context).textTheme.titleLarge),
  );

  List<Widget> _consent(AppLocalizations l10n) {
    final body = Theme.of(context).textTheme.bodyLarge;
    return [
      _heading(l10n.tasteConsentTitle),
      const SizedBox(height: RelaySpacing.sm),
      Text(l10n.tasteConsentIntro, style: body),
      for (final (title, text) in [
        (l10n.tasteConsentStoredTitle, l10n.tasteConsentStoredBody),
        (l10n.tasteConsentAgeTitle, l10n.tasteConsentAgeBody),
        (l10n.tasteConsentSeesTitle, l10n.tasteConsentSeesBody),
        (l10n.tasteConsentTrialTitle, l10n.tasteConsentTrialBody),
        (l10n.tasteConsentLeaveTitle, l10n.tasteConsentLeaveBody),
      ]) ...[
        const SizedBox(height: RelaySpacing.lg),
        Text.rich(
          TextSpan(
            children: [
              TextSpan(
                text: '$title ',
                style: body?.copyWith(fontWeight: FontWeight.w600),
              ),
              TextSpan(text: text),
            ],
          ),
          style: body,
        ),
      ],
      const SizedBox(height: RelaySpacing.lg),
      TasteCheck(
        label: l10n.tasteConsentAgree,
        value: _agreed,
        error: _tried && !_agreed ? l10n.tasteConsentMissing : null,
        onChanged: (value) => setState(() => _agreed = value),
      ),
    ];
  }

  List<Widget> _askBirthDate(AppLocalizations l10n) => [
    _heading(l10n.tasteBirthTitle),
    const SizedBox(height: RelaySpacing.lg),
    RelayTextField(
      key: const ValueKey('birth-date'),
      label: l10n.tasteBirthLabel,
      controller: _birthDate,
      suffix: RelayIconButton(
        icon: Icons.calendar_month_rounded,
        tooltip: l10n.tasteCalendar,
        onPressed: _chooseBirthDate,
      ),
      helper: l10n.tasteBirthHelp,
      error: _tried && _isAdult() == null ? l10n.tasteBirthInvalid : null,
      exactText: true,
      keyboardType: TextInputType.datetime,
      textInputAction: TextInputAction.done,
      onChanged: (_) => setState(() {}),
      onSubmitted: (_) => _next(),
    ),
  ];

  List<Widget> _about(AppLocalizations l10n) => [
    _heading(l10n.tasteAboutTitle),
    const SizedBox(height: RelaySpacing.lg),
    ProfileFields(draft: _draft, showErrors: _tried),
    const SizedBox(height: RelaySpacing.xl),
    TasteCheck(
      label: l10n.tasteConsentIntroductions,
      help: l10n.tasteConsentIntroductionsHelp,
      value: _introductions,
      onChanged: (value) => setState(() => _introductions = value),
    ),
    if (!_introductions) ...[
      const SizedBox(height: RelaySpacing.xs),
      Text(l10n.tasteIntroOffHelp),
    ],
  ];
}
