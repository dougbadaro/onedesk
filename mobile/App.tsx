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
  base: '#202025',
  panel: '#19191E',
  field: '#141418',
  raised: '#34284B',
  border: '#45414F',
  accent: '#CFB9FF',
  text: '#F0EDF5',
  muted: '#ACA7B6',
};

const PAGE_MAX_WIDTH = 900;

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
      <View style={styles.header}>
        <Image source={require('./assets/encontro.png')} style={styles.mark} />
        <Text accessibilityRole="header" style={styles.brand}>OneDesk</Text>
      </View>
      <ScrollView keyboardShouldPersistTaps="handled">
        <View style={[styles.page, {paddingHorizontal: padding}]}>
          <View style={[styles.inviteField, focused && styles.focusedField]}>
            <TextInput
              accessibilityLabel="Convite do outro PC"
              placeholder="Convite do outro PC"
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
            <Pressable accessibilityRole="button" accessibilityLabel="Conectar"
              disabled={opening} onPress={() => void open(null)}
              style={({pressed}) => [styles.connectButton, (pressed || opening) && styles.dimmed]}>
              <Text style={styles.connectIcon}>→</Text>
            </Pressable>
          </View>
          {opening && (
            <Text accessibilityLiveRegion="polite" style={styles.body}>Conectando ao PC…</Text>
          )}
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
            <Text accessibilityRole="header" style={styles.section}>Computadores</Text>
          </View>
          {computers.length === 0 ? (
            <Text style={styles.body}>Os computadores aparecem aqui após a primeira conexão.</Text>
          ) : (
            <View style={styles.devices}>
              {computers.map(device => (
                <View key={device.id} style={styles.deviceTile}>
                  <View style={styles.deviceRow}>
                    <Pressable accessibilityRole="button" accessibilityLabel={`Reconectar a ${device.name}`}
                      disabled={opening || savingName} onPress={() => void open(device.id)}
                      style={({pressed}) => [styles.deviceConnect, (pressed || opening) && styles.dimmed]}>
                      <Image source={require('./assets/computador.png')} style={styles.deviceIcon} />
                      <Text numberOfLines={1} style={styles.itemTitle}>{device.name}</Text>
                    </Pressable>
                    {renaming !== device.id && (
                      <Pressable accessibilityRole="button" accessibilityLabel={`Opções de ${device.name}`}
                        disabled={opening || savingName} style={styles.deviceMenu}
                        onPress={() => Alert.alert(device.name, undefined, [
                          {text: 'Cancelar', style: 'cancel'},
                          {text: 'Renomear', onPress: () => {setName(device.name); setRenaming(device.id);}},
                          {text: 'Remover', style: 'destructive', onPress: () => confirmRemoval(device)},
                        ])}>
                        <Text style={styles.menuIcon}>⋯</Text>
                      </Pressable>
                    )}
                  </View>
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
                  ) : null}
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
  page: {width: '100%', maxWidth: PAGE_MAX_WIDTH, alignSelf: 'center',
    paddingTop: 9, paddingBottom: 24, gap: 9},
  header: {flexDirection: 'row', alignItems: 'center', gap: 8, backgroundColor: palette.panel,
    borderBottomWidth: StyleSheet.hairlineWidth, borderColor: palette.border,
    paddingHorizontal: 16, minHeight: 48},
  mark: {width: 22, height: 22},
  brand: {color: palette.text, fontSize: 16, fontWeight: '600'},
  libraryBar: {borderBottomWidth: StyleSheet.hairlineWidth, borderColor: palette.border,
    paddingVertical: 8, marginTop: 6},
  devices: {gap: 8},
  deviceTile: {borderRadius: 5, backgroundColor: palette.panel, borderWidth: 1,
    borderColor: palette.border},
  deviceRow: {flexDirection: 'row', alignItems: 'center', gap: 8},
  deviceConnect: {flex: 1, minHeight: 48, flexDirection: 'row', alignItems: 'center',
    gap: 9, paddingHorizontal: 9},
  deviceMenu: {minHeight: 48, minWidth: 48, alignItems: 'center', justifyContent: 'center'},
  menuIcon: {color: palette.muted, fontSize: 18},
  deviceActions: {flexDirection: 'row', flexWrap: 'wrap', justifyContent: 'flex-end'},
  deviceEditor: {paddingHorizontal: 8},
  renameInput: {backgroundColor: palette.base, color: palette.text, borderRadius: 6,
    fontSize: 16, minHeight: 48, paddingHorizontal: 10},
  deviceIcon: {width: 18, height: 18},
  section: {color: palette.text, fontSize: 14, fontWeight: '600'},
  itemTitle: {flex: 1, color: palette.text, fontSize: 14, fontWeight: '500'},
  body: {color: palette.muted, fontSize: 15, lineHeight: 21},
  inviteField: {backgroundColor: palette.field, borderColor: palette.border, borderWidth: 1,
    borderRadius: 5, flexDirection: 'row', alignItems: 'center'},
  focusedField: {borderColor: palette.accent},
  input: {
    flex: 1,
    minWidth: 56,
    color: palette.text,
    fontSize: 16,
    paddingHorizontal: 12,
    paddingVertical: 8,
    minHeight: 48,
  },
  connectButton: {minHeight: 48, minWidth: 48, alignItems: 'center', justifyContent: 'center',
    borderLeftWidth: StyleSheet.hairlineWidth, borderColor: palette.border},
  connectIcon: {color: palette.accent, fontSize: 19},
  action: {
    minHeight: 48,
    justifyContent: 'center',
    alignItems: 'center',
    borderRadius: 8,
    paddingHorizontal: 15,
    paddingVertical: 9,
  },
  primaryAction: {backgroundColor: palette.raised},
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
