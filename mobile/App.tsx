import React, {useEffect, useState} from 'react';
import {
  Alert,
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
import {SafeAreaProvider, SafeAreaView, useSafeAreaInsets} from 'react-native-safe-area-context';

type UpdateOffer = {
  stage: 'AVAILABLE' | 'DOWNLOADING' | 'READY';
  version: string;
  progress: number;
  error?: string;
};

type Computer = {id: string; name: string};

type OneDeskPlatform = {
  computers(): Promise<Computer[]>;
  forget(id: string): Promise<boolean>;
  rename(id: string, name: string): Promise<boolean>;
  paste(): Promise<string | null>;
  open(invite: string, saved: string | null): Promise<string | null>;
  checkUpdate(): Promise<UpdateOffer | null>;
  actOnUpdate(): Promise<void>;
};

const native = NativeModules.OneDeskPlatform as OneDeskPlatform;
const palette = {
  base: '#131313',
  panel: '#252525',
  raised: '#343434',
  border: '#555555',
  accent: '#F1F1F1',
  banner: '#B63830',
  primary: '#AC342C',
  text: '#F8F8F8',
  muted: '#BBBBBB',
};

const PAGE_MAX_WIDTH = 900;
const CARD_GAP = 12;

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
  const {width} = useWindowDimensions();
  const insets = useSafeAreaInsets();
  const usableWidth = width - insets.left - insets.right;
  const tablet = usableWidth >= 700;
  const padding = tablet ? 34 : 20;
  const contentWidth = Math.min(usableWidth, PAGE_MAX_WIDTH) - padding * 2;
  const columns = contentWidth >= 690 ? 3 : contentWidth >= 480 ? 2 : 1;
  const cardWidth = Math.max(0, Math.floor((contentWidth - CARD_GAP * (columns - 1)) / columns));
  const [invite, setInvite] = useState('');
  const [focused, setFocused] = useState(false);
  const [computers, setComputers] = useState<Computer[]>([]);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [name, setName] = useState('');
  const [savingName, setSavingName] = useState(false);
  const [opening, setOpening] = useState(false);
  const [notice, setNotice] = useState('');
  const [offer, setOffer] = useState<UpdateOffer | null>(null);

  useEffect(() => {
    let active = true;
    let receivedUpdate = false;
    native.computers().then(value => {
      if (active) setComputers(value);
    }, () => {
      if (active) setNotice('Falha ao abrir os computadores salvos.');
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

  async function open(saved: string | null) {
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
      setComputers(await native.computers());
      if (!outcome && !saved) setInvite('');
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

  async function forget(device: Computer) {
    try {
      if (await native.forget(device.id)) {
        setComputers(await native.computers());
        if (renaming === device.id) setRenaming(null);
        setNotice('');
        return;
      }
    } catch {
      // A mensagem também cobre falhas da plataforma.
    }
    setNotice('Não foi possível remover este computador.');
  }

  function confirmRemoval(device: Computer) {
    Alert.alert('Remover computador', `Remover “${device.name}” dos recentes?`, [
      {text: 'Cancelar', style: 'cancel'},
      {text: 'Remover', style: 'destructive', onPress: () => void forget(device)},
    ]);
  }

  async function saveName(id: string) {
    if (savingName || !name.trim()) return;
    const title = name.trim();
    Keyboard.dismiss();
    setSavingName(true);
    try {
      if (await native.rename(id, title)) {
        setComputers(items => items.map(device => device.id === id ? {...device, name: title} : device));
        setRenaming(null);
        setNotice('');
        return;
      }
    } catch {
      // Mantém o nome digitado para tentar novamente.
    } finally {
      setSavingName(false);
    }
    setNotice('Não foi possível renomear este computador.');
  }

  return (
    <SafeAreaView style={styles.safeArea}>
      <StatusBar barStyle="light-content" />
      <View style={styles.banner}>
        <Text style={styles.bannerText}>{opening ? 'Conectando ao PC…' : 'Conexão por convite'}</Text>
      </View>
      <View style={styles.header}>
        <Pressable style={styles.headerButton} accessibilityRole="button" accessibilityLabel="Menu"
          onPress={() => Alert.alert('OneDesk', 'Conecte ao computador com o convite do OneDesk.', [
            {text: 'Fechar', style: 'cancel'},
          ])}>
          <Text style={styles.headerIcon}>☰</Text>
        </Pressable>
        <View style={styles.brandGroup}>
          <Image source={require('./assets/encontro.png')} style={styles.mark} />
          <Text accessibilityRole="header" style={styles.brand}>OneDesk</Text>
        </View>
        <View style={styles.headerButton} />
      </View>
      <ScrollView keyboardShouldPersistTaps="handled">
        <View style={[styles.page, {paddingHorizontal: padding}, tablet && styles.wide]}>
          <View style={[styles.inviteField, focused && styles.focusedField]}>
            <TextInput
              accessibilityLabel="Convite do outro PC"
              placeholder="Digite ou cole o convite remoto"
              placeholderTextColor={palette.muted}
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
              onSubmitEditing={() => { if (!opening) void open(null); }}
            />
            <Action disabled={opening} onPress={() => void paste()}>Colar</Action>
          </View>
          <View style={styles.connectionActions}>
            <Action tone="primary" disabled={opening} onPress={() => void open(null)}>
              {opening ? 'Conectando…' : 'Conectar'}
            </Action>
          </View>
          {!!notice && (
            <Text accessibilityLiveRegion="polite" accessibilityRole="alert" style={styles.notice}>
              {notice}
            </Text>
          )}
          {!!offer && (
            <UpdateNotice offer={offer} onPress={() => {
              native.actOnUpdate().catch(() => setNotice('Não foi possível iniciar a atualização.'));
            }} />
          )}
          <View style={styles.libraryBar}>
            <Text accessibilityRole="header" style={styles.section}>Computadores recentes</Text>
          </View>
          {computers.length === 0 ? (
            <Text style={styles.body}>Os computadores aparecem aqui após a primeira conexão.</Text>
          ) : (
            <View style={styles.devices}>
              {computers.map(device => (
                <View key={device.id} style={[styles.deviceTile, {width: cardWidth}]}>
                  <Pressable accessibilityRole="button" accessibilityLabel={`Reconectar a ${device.name}`}
                    disabled={opening || savingName} onPress={() => void open(device.id)}
                    style={opening && styles.dimmed}>
                    <View style={styles.preview}>
                      <Image source={require('./assets/computador.png')} style={styles.deviceIcon} />
                    </View>
                    <Text numberOfLines={1} style={styles.itemTitle}>{device.name}</Text>
                  </Pressable>
                  {renaming === device.id ? (
                    <View style={styles.deviceEditor}>
                      <TextInput accessibilityLabel="Novo nome do computador" autoFocus
                        maxLength={60} style={styles.renameInput} value={name}
                        onChangeText={setName} onSubmitEditing={() => void saveName(device.id)}
                        editable={!savingName} returnKeyType="done" />
                      <View style={styles.deviceActions}>
                        <Action disabled={savingName} onPress={() => setRenaming(null)}>Cancelar</Action>
                        <Action tone="primary" disabled={savingName || !name.trim()}
                          onPress={() => void saveName(device.id)}>Salvar</Action>
                      </View>
                    </View>
                  ) : (
                    <View style={styles.deviceActions}>
                      <Action disabled={opening || savingName}
                        onPress={() => {setName(device.name); setRenaming(device.id);}}>Renomear</Action>
                      <Action disabled={opening || savingName}
                        onPress={() => confirmRemoval(device)}>Remover</Action>
                    </View>
                  )}
                </View>
              ))}
            </View>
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
  safeArea: {flex: 1, backgroundColor: palette.base},
  banner: {backgroundColor: palette.banner, alignItems: 'center', paddingVertical: 6},
  bannerText: {color: palette.text, fontSize: 14, fontWeight: '600'},
  page: {width: '100%', maxWidth: PAGE_MAX_WIDTH, alignSelf: 'center',
    paddingTop: 14, paddingBottom: 32, gap: 12},
  wide: {paddingTop: 22},
  header: {flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between',
    paddingHorizontal: 12, minHeight: 64},
  headerButton: {width: 48, minHeight: 48, alignItems: 'center', justifyContent: 'center'},
  headerIcon: {color: palette.text, fontSize: 24},
  brandGroup: {flexDirection: 'row', alignItems: 'center', gap: 8},
  mark: {width: 32, height: 32},
  brand: {color: palette.text, fontSize: 25, fontWeight: '700'},
  connectionActions: {alignItems: 'center', marginBottom: 1},
  libraryBar: {borderBottomWidth: StyleSheet.hairlineWidth, borderColor: palette.border,
    paddingVertical: 10, marginTop: 20},
  devices: {flexDirection: 'row', flexWrap: 'wrap', gap: CARD_GAP, alignItems: 'flex-start'},
  deviceTile: {borderRadius: 6,
    overflow: 'hidden', backgroundColor: palette.panel, borderBottomWidth: 3,
    borderBottomColor: '#567298'},
  deviceActions: {flexDirection: 'row', flexWrap: 'wrap', justifyContent: 'flex-end'},
  deviceEditor: {paddingHorizontal: 8},
  renameInput: {backgroundColor: palette.base, color: palette.text, borderRadius: 6,
    fontSize: 16, minHeight: 48, paddingHorizontal: 10},
  preview: {height: 140, alignItems: 'center', justifyContent: 'center',
    backgroundColor: '#28313A'},
  deviceIcon: {width: 52, height: 52},
  section: {color: palette.text, fontSize: 16, fontWeight: '600'},
  itemTitle: {color: palette.text, fontSize: 15, fontWeight: '700', padding: 11},
  body: {color: palette.muted, fontSize: 15, lineHeight: 21},
  inviteField: {backgroundColor: '#3C3C3C', borderColor: '#3C3C3C', borderWidth: 1,
    borderRadius: 8, flexDirection: 'row', alignItems: 'center', paddingHorizontal: 4},
  focusedField: {borderColor: palette.accent},
  input: {
    flex: 1,
    minWidth: 56,
    color: palette.text,
    fontSize: 16,
    paddingHorizontal: 12,
    paddingVertical: 12,
    minHeight: 52,
  },
  action: {
    minHeight: 48,
    justifyContent: 'center',
    alignItems: 'center',
    borderRadius: 8,
    paddingHorizontal: 15,
    paddingVertical: 9,
  },
  primaryAction: {backgroundColor: palette.primary, minWidth: 100},
  softAction: {backgroundColor: palette.raised},
  actionText: {fontSize: 15, fontWeight: '500', color: palette.accent, textAlign: 'center'},
  primaryText: {color: palette.text},
  dimmed: {opacity: 0.65},
  notice: {fontSize: 15, color: palette.accent},
  update: {
    flexDirection: 'row',
    flexWrap: 'wrap',
    alignItems: 'center',
    gap: 10,
    borderTopColor: palette.border,
    borderTopWidth: StyleSheet.hairlineWidth,
    paddingVertical: 11,
  },
  updateText: {flexGrow: 1, flexShrink: 1, flexBasis: 165, gap: 2},
  updateTitle: {color: palette.text, fontSize: 15, fontWeight: '600'},
  updatePercent: {color: palette.accent, fontSize: 15, fontVariant: ['tabular-nums']},
});
