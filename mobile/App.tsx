import React, {useEffect, useState} from 'react';
import {
  DeviceEventEmitter,
  Image,
  Keyboard,
  NativeModules,
  Platform,
  Pressable,
  ScrollView,
  StatusBar,
  StyleSheet,
  Text,
  TextInput,
  View,
  useWindowDimensions,
} from 'react-native';
import {SafeAreaProvider, SafeAreaView} from 'react-native-safe-area-context';

type UpdateOffer = {
  stage: 'AVAILABLE' | 'DOWNLOADING' | 'READY';
  version: string;
  progress: number;
  error?: string;
};

type OneDeskPlatform = {
  saved(): Promise<boolean>;
  forget(): Promise<boolean>;
  paste(): Promise<string | null>;
  open(invite: string, saved: boolean): Promise<string | null>;
  checkUpdate(): Promise<UpdateOffer | null>;
  actOnUpdate(): Promise<void>;
};

const native = NativeModules.OneDeskPlatform as OneDeskPlatform;
const iris = {
  base: '#100D15',
  panel: '#1B1526',
  raised: '#241B32',
  border: '#3A2E4D',
  accent: '#D5CAFF',
  primary: '#554395',
  text: '#F5F1F8',
  muted: '#BEB3CB',
};

function Action({
  children,
  onPress,
  tone = 'quiet',
  disabled = false,
}: {
  children: string;
  onPress: () => void;
  tone?: 'primary' | 'quiet' | 'soft';
  disabled?: boolean;
}) {
  return (
    <Pressable
      accessibilityRole="button"
      disabled={disabled}
      onPress={onPress}
      style={({pressed}) => [
        styles.action,
        tone === 'primary' && styles.primaryAction,
        tone === 'soft' && styles.softAction,
        (pressed || disabled) && styles.dimmed,
      ]}>
      <Text style={[styles.actionText, tone === 'primary' && styles.primaryText]}>
        {children}
      </Text>
    </Pressable>
  );
}

function UpdateNotice({offer, onPress}: {offer: UpdateOffer; onPress: () => void}) {
  const downloading = offer.stage === 'DOWNLOADING';
  const ready = offer.stage === 'READY';
  const status = ready ? 'Atualização pronta' : downloading ? 'Baixando atualização' : 'Nova versão disponível';
  return (
    <View style={styles.update}>
      <View style={styles.updateText}>
        <Text accessibilityLiveRegion="polite" style={styles.updateTitle}>{status}</Text>
        <Text style={styles.body}>{offer.error ?? `OneDesk ${offer.version}`}</Text>
      </View>
      {downloading ? (
        offer.progress >= 0 && (
          <Text
            accessibilityRole="progressbar"
            accessibilityValue={{min: 0, max: 100, now: offer.progress}}
            style={styles.updatePercent}>
            {offer.progress}%
          </Text>
        )
      ) : (
        <Action tone="soft" onPress={onPress}>{ready ? 'Instalar' : 'Baixar'}</Action>
      )}
    </View>
  );
}

function Home() {
  const {width, fontScale} = useWindowDimensions();
  const split = width >= 740 && (width - 64) / fontScale >= 590;
  const [invite, setInvite] = useState('');
  const [focused, setFocused] = useState(false);
  const [hasComputer, setHasComputer] = useState(false);
  const [opening, setOpening] = useState(false);
  const [notice, setNotice] = useState('');
  const [offer, setOffer] = useState<UpdateOffer | null>(null);

  useEffect(() => {
    let active = true;
    let receivedUpdate = false;
    native.saved().then(value => {
      if (active) setHasComputer(value);
    }, () => {
      if (active) setNotice('Falha ao abrir o PC salvo.');
    });
    const listener = Platform.OS === 'android'
      ? DeviceEventEmitter.addListener('OneDeskUpdate', (value: UpdateOffer | null) => {
          receivedUpdate = true;
          setOffer(value);
        })
      : undefined;
    if (Platform.OS === 'android') {
      native.checkUpdate().then(value => {
        if (active && !receivedUpdate) setOffer(value);
      }, () => {});
    }
    return () => {
      active = false;
      listener?.remove();
    };
  }, []);

  async function open(saved: boolean) {
    const value = invite.trim();
    if (!saved && !value) {
      setNotice('Cole o convite completo do OneDesk.');
      return;
    }
    Keyboard.dismiss();
    setNotice('');
    setOpening(true);
    try {
      const outcome = await native.open(value, saved);
      setNotice(outcome ?? '');
      const hasSaved = await native.saved();
      setHasComputer(hasSaved);
      if (!outcome && hasSaved) setInvite('');
    } catch {
      setNotice('Não foi possível abrir a sessão.');
    } finally {
      setOpening(false);
    }
  }

  async function paste() {
    try {
      const text = (await native.paste())?.trim();
      if (!text) {
        setNotice('Copie o convite no PC e tente novamente.');
        return;
      }
      setInvite(text.slice(0, 512));
      setNotice('');
    } catch {
      setNotice('Não foi possível ler o convite copiado.');
    }
  }

  async function forget() {
    try {
      if (await native.forget()) {
        setHasComputer(false);
        setNotice('');
        return;
      }
    } catch {
      // A mensagem também cobre falhas da plataforma.
    }
    setNotice('Não foi possível remover o PC salvo.');
  }

  return (
    <SafeAreaView style={styles.safeArea}>
      <StatusBar barStyle="light-content" />
      <ScrollView keyboardShouldPersistTaps="handled">
        <View style={[styles.page, split && styles.wide]}>
          <View style={styles.header}>
            <Image source={require('./assets/encontro.png')} style={styles.mark} />
            <Text accessibilityRole="header" style={styles.brand}>OneDesk</Text>
          </View>

          <View style={[styles.workspace, split && styles.columns]}>
            <View style={[styles.connectCard, split && styles.mainColumn]}>
              <Text accessibilityRole="header" style={styles.title}>Conectar a um PC</Text>
              <Text style={styles.body}>Inicie o compartilhamento no computador e cole o convite aqui.</Text>

              <Text style={styles.fieldLabel}>Convite do outro PC</Text>
              <View style={[styles.inviteField, focused && styles.focusedField]}>
                <TextInput
                  accessibilityLabel="Convite do outro PC"
                  placeholder="Cole ou digite o convite"
                  placeholderTextColor={iris.muted}
                  style={styles.input}
                  value={invite}
                  maxLength={512}
                  autoCapitalize="none"
                  autoCorrect={false}
                  spellCheck={false}
                  importantForAutofill="no"
                  returnKeyType="go"
                  onFocus={() => setFocused(true)}
                  onBlur={() => setFocused(false)}
                  onChangeText={setInvite}
                  onSubmitEditing={() => { if (!opening) void open(false); }}
                />
                <Action disabled={opening} onPress={() => void paste()}>Colar</Action>
              </View>
              {!!notice && (
                <Text accessibilityLiveRegion="polite" accessibilityRole="alert" style={styles.notice}>{notice}</Text>
              )}
              <Action tone="primary" disabled={opening} onPress={() => void open(false)}>
                {opening ? 'Conectando…' : 'Conectar'}
              </Action>
            </View>

            <View style={[styles.savedSection, split && styles.sideColumn]}>
              <Text accessibilityRole="header" style={styles.section}>Computador salvo</Text>
              <View style={styles.savedRow}>
                <View style={styles.deviceBadge}>
                  <Image source={require('./assets/computador.png')} style={styles.deviceIcon} />
                </View>
                <View style={styles.deviceText}>
                  <Text style={styles.itemTitle}>{hasComputer ? 'Último PC conectado' : 'Nenhum PC salvo'}</Text>
                  <Text style={styles.body}>
                    {hasComputer ? 'Use o convite salvo para voltar à tela.' : 'Seu primeiro PC fica disponível aqui para reconectar.'}
                  </Text>
                </View>
              </View>
              {hasComputer && (
                <View style={styles.savedActions}>
                  <Action tone="soft" disabled={opening} onPress={() => void open(true)}>Reconectar</Action>
                  <Action disabled={opening} onPress={() => void forget()}>Remover</Action>
                </View>
              )}
            </View>
          </View>

          {!!offer && (
            <UpdateNotice offer={offer} onPress={() => {
              native.actOnUpdate().catch(() => setNotice('Não foi possível iniciar a atualização.'));
            }} />
          )}
        </View>
      </ScrollView>
    </SafeAreaView>
  );
}

export default function App() {
  return <SafeAreaProvider><Home /></SafeAreaProvider>;
}

const styles = StyleSheet.create({
  safeArea: {flex: 1, backgroundColor: iris.base},
  page: {
    width: '100%',
    maxWidth: 540,
    alignSelf: 'center',
    paddingHorizontal: 20,
    paddingTop: 20,
    paddingBottom: 32,
    gap: 24,
  },
  wide: {maxWidth: 1008, paddingHorizontal: 32, paddingTop: 30, gap: 28},
  header: {flexDirection: 'row', alignItems: 'center', gap: 11},
  mark: {width: 36, height: 36},
  brand: {color: iris.text, fontSize: 24, fontWeight: '700'},
  workspace: {gap: 24},
  columns: {flexDirection: 'row', alignItems: 'flex-start', gap: 26},
  mainColumn: {flex: 1.25},
  sideColumn: {flex: 1},
  connectCard: {
    backgroundColor: iris.panel,
    borderColor: iris.border,
    borderWidth: 1,
    borderRadius: 28,
    padding: 22,
    gap: 10,
  },
  savedSection: {gap: 12, paddingTop: 8},
  savedRow: {
    backgroundColor: iris.panel,
    borderRadius: 22,
    flexDirection: 'row',
    alignItems: 'center',
    gap: 12,
    padding: 16,
  },
  deviceBadge: {backgroundColor: iris.raised, borderRadius: 24, width: 46, height: 46,
    alignItems: 'center', justifyContent: 'center'},
  deviceIcon: {width: 27, height: 27},
  deviceText: {flex: 1, gap: 4},
  savedActions: {flexDirection: 'row', flexWrap: 'wrap', gap: 8},
  title: {color: iris.text, fontSize: 27, fontWeight: '700'},
  section: {color: iris.text, fontSize: 20, fontWeight: '600'},
  itemTitle: {color: iris.text, fontSize: 16, fontWeight: '600'},
  body: {color: iris.muted, fontSize: 15, lineHeight: 21},
  fieldLabel: {color: iris.text, fontSize: 14, fontWeight: '600', marginTop: 8},
  inviteField: {
    backgroundColor: iris.base,
    borderColor: iris.border,
    borderWidth: 1,
    borderRadius: 20,
    flexDirection: 'row',
    alignItems: 'center',
    paddingHorizontal: 4,
    marginBottom: 4,
  },
  focusedField: {borderColor: iris.accent},
  input: {
    flex: 1,
    minWidth: 56,
    color: iris.text,
    fontSize: 16,
    paddingHorizontal: 12,
    paddingVertical: 12,
    minHeight: 52,
  },
  action: {
    minHeight: 48,
    justifyContent: 'center',
    alignItems: 'center',
    borderRadius: 26,
    paddingHorizontal: 15,
    paddingVertical: 9,
  },
  primaryAction: {backgroundColor: iris.primary},
  softAction: {backgroundColor: iris.raised},
  actionText: {fontSize: 15, fontWeight: '600', color: iris.accent, textAlign: 'center'},
  primaryText: {color: iris.text},
  dimmed: {opacity: 0.65},
  notice: {fontSize: 15, color: iris.accent},
  update: {
    flexDirection: 'row',
    flexWrap: 'wrap',
    alignItems: 'center',
    gap: 10,
    borderTopColor: iris.border,
    borderTopWidth: StyleSheet.hairlineWidth,
    paddingVertical: 11,
  },
  updateText: {flexGrow: 1, flexShrink: 1, flexBasis: 165, gap: 2},
  updateTitle: {color: iris.text, fontSize: 15, fontWeight: '600'},
  updatePercent: {color: iris.accent, fontSize: 15, fontVariant: ['tabular-nums']},
});
