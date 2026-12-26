import 'package:material_ui/material_ui.dart';

import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_text_field.dart';
import '../../../../core/ui/tokens/relay_spacing.dart';
import '../../domain/taste_models.dart';
import 'taste_chip.dart';
import 'taste_labels.dart';

/// The language of every profile. All memes are English for now, so nobody is
/// asked.
const String memeLanguage = 'en';

/// What somebody is entering about themselves. The screen that owns it
/// disposes it.
class ProfileDraft {
  ProfileDraft([TasteProfile? from])
    : nickname = TextEditingController(text: from?.nickname),
      city = TextEditingController(text: from?.city),
      intent = from?.intent ?? TasteIntent.open,
      humourTags = {...?from?.humourTags};

  final TextEditingController nickname;
  final TextEditingController city;
  TasteIntent intent;
  final Set<HumourTag> humourTags;

  /// The profile, or null while a field is empty or too long.
  TasteProfile? read() {
    final nickname = this.nickname.text.trim();
    final city = this.city.text.trim();
    if (!_fits(nickname, maxNicknameLength) || !_fits(city, maxCityLength)) {
      return null;
    }
    return TasteProfile(
      nickname: nickname,
      city: city,
      language: memeLanguage,
      intent: intent,
      humourTags: humourTags.toList(),
    );
  }

  /// The server counts Unicode characters, not what looks like one.
  static bool _fits(String text, int max) =>
      text.isNotEmpty && text.runes.length <= max;

  void dispose() {
    nickname.dispose();
    city.dispose();
  }
}

/// The fields of a [ProfileDraft], for joining and for the settings.
class ProfileFields extends StatefulWidget {
  const ProfileFields({
    super.key,
    required this.draft,
    required this.showErrors,
  });

  final ProfileDraft draft;
  final bool showErrors;

  @override
  State<ProfileFields> createState() => _ProfileFieldsState();
}

class _ProfileFieldsState extends State<ProfileFields> {
  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final draft = widget.draft;
    String? error(TextEditingController field, int max) {
      final text = field.text.trim();
      if (!widget.showErrors || ProfileDraft._fits(text, max)) return null;
      return text.isEmpty
          ? l10n.tasteFieldRequired
          : l10n.tasteFieldTooLong(max);
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        RelayTextField(
          key: const ValueKey('nickname'),
          label: l10n.tasteNickname,
          controller: draft.nickname,
          helper: l10n.tasteNicknameHelp,
          error: error(draft.nickname, maxNicknameLength),
          maxLength: maxNicknameLength,
          onChanged: (_) => setState(() {}),
        ),
        const SizedBox(height: RelaySpacing.lg),
        RelayTextField(
          key: const ValueKey('city'),
          label: l10n.tasteCity,
          controller: draft.city,
          error: error(draft.city, maxCityLength),
          maxLength: maxCityLength,
          textCapitalization: TextCapitalization.words,
          onChanged: (_) => setState(() {}),
        ),
        _Choices(
          title: l10n.tasteLookingFor,
          chips: [
            for (final intent in TasteIntent.values)
              TasteChip(
                label: intentLabel(l10n, intent),
                selected: draft.intent == intent,
                onTap: () => setState(() => draft.intent = intent),
              ),
          ],
        ),
        _Choices(
          title: l10n.tasteHumour,
          chips: [
            for (final tag in HumourTag.values)
              TasteChip(
                label: humourLabel(l10n, tag),
                selected: draft.humourTags.contains(tag),
                onTap: () => setState(() {
                  if (!draft.humourTags.remove(tag) &&
                      draft.humourTags.length < maxHumourTags) {
                    draft.humourTags.add(tag);
                  }
                }),
              ),
          ],
        ),
      ],
    );
  }
}

class _Choices extends StatelessWidget {
  const _Choices({required this.title, required this.chips});

  final String title;
  final List<Widget> chips;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      const SizedBox(height: RelaySpacing.xl),
      Semantics(
        header: true,
        child: Text(title, style: Theme.of(context).textTheme.titleMedium),
      ),
      const SizedBox(height: RelaySpacing.sm),
      Wrap(
        spacing: RelaySpacing.sm,
        runSpacing: RelaySpacing.sm,
        children: chips,
      ),
    ],
  );
}
