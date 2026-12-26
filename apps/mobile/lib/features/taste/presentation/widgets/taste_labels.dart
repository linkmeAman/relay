import '../../../../core/l10n/app_localizations.dart';
import '../../domain/taste_models.dart';

String intentLabel(AppLocalizations l10n, TasteIntent intent) =>
    switch (intent) {
      TasteIntent.casualTalk => l10n.tasteIntentCasual,
      TasteIntent.friendship => l10n.tasteIntentFriendship,
      TasteIntent.open => l10n.tasteIntentOpen,
    };

String humourLabel(AppLocalizations l10n, HumourTag tag) => switch (tag) {
  HumourTag.dry => l10n.tasteTagDry,
  HumourTag.absurd => l10n.tasteTagAbsurd,
  HumourTag.wholesome => l10n.tasteTagWholesome,
  HumourTag.dark => l10n.tasteTagDark,
  HumourTag.puns => l10n.tasteTagPuns,
  HumourTag.sarcastic => l10n.tasteTagSarcastic,
  HumourTag.niche => l10n.tasteTagNiche,
};

String toneLabel(AppLocalizations l10n, TasteTone tone) => switch (tone) {
  TasteTone.soMe => l10n.tasteToneSoMe,
  TasteTone.darkButFunny => l10n.tasteToneDark,
  TasteTone.sendingToFriend => l10n.tasteToneSending,
};

String reasonLabel(AppLocalizations l10n, TasteReportReason reason) =>
    switch (reason) {
      TasteReportReason.spam => l10n.tasteReasonSpam,
      TasteReportReason.harassment => l10n.tasteReasonHarassment,
      TasteReportReason.underage => l10n.tasteReasonUnderage,
      TasteReportReason.sexual => l10n.tasteReasonSexual,
      TasteReportReason.threat => l10n.tasteReasonThreat,
      TasteReportReason.other => l10n.tasteReasonOther,
    };
