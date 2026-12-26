import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_button.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../../../core/ui/components/relay_snackbar.dart';
import '../../application/taste_access_controller.dart';
import '../../application/taste_result.dart';
import '../../domain/taste_models.dart';
import '../taste_routes.dart';
import '../widgets/profile_fields.dart';
import '../widgets/taste_actions.dart';
import '../widgets/taste_gate.dart';

/// Changes the profile in Memes.
class TasteProfileScreen extends ConsumerWidget {
  const TasteProfileScreen({super.key, this.topBanner});

  final Widget? topBanner;

  Future<void> _save(
    BuildContext context,
    WidgetRef ref,
    TasteMembership membership,
    TasteProfile profile,
  ) async {
    final result = await ref
        .read(tasteAccessProvider.notifier)
        .updateProfile(membership, profile);
    if (!context.mounted) return;
    if (result is! TasteDone) return showTasteFailure(context, result);
    RelaySnackbar.show(
      context,
      message: AppLocalizations.of(context).tasteProfileSaved,
    );
    context.goNamed(TasteRoutes.settingsName);
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) => TasteGate<TasteMember>(
    title: AppLocalizations.of(context).tasteProfileEdit,
    topBanner: topBanner,
    builder: (_, member, changing) => _Form(
      // A change from another phone starts the form anew: what was typed here
      // was meant for the old profile.
      key: ValueKey((member.membership.id, member.membership.generation)),
      profile: member.membership.profile,
      saving: changing,
      topBanner: topBanner,
      onSave: (profile) => _save(context, ref, member.membership, profile),
    ),
  );
}

class _Form extends StatefulWidget {
  const _Form({
    super.key,
    required this.profile,
    required this.saving,
    required this.topBanner,
    required this.onSave,
  });

  final TasteProfile profile;
  final bool saving;
  final Widget? topBanner;
  final ValueChanged<TasteProfile> onSave;

  @override
  State<_Form> createState() => _FormState();
}

class _FormState extends State<_Form> {
  late final _draft = ProfileDraft(widget.profile);
  bool _tried = false;

  @override
  void dispose() {
    _draft.dispose();
    super.dispose();
  }

  void _save() {
    setState(() => _tried = true);
    if (_draft.read() case final profile?) widget.onSave(profile);
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    return RelayScaffold(
      title: l10n.tasteProfileEdit,
      topBanner: widget.topBanner,
      bottomBar: RelayButton(
        label: l10n.actionSave,
        size: RelayButtonSize.large,
        expand: true,
        loading: widget.saving,
        onPressed: _save,
      ),
      child: ProfileFields(draft: _draft, showErrors: _tried),
    );
  }
}
