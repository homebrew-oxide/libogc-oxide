// SPDX-License-Identifier: LGPL-2.1-or-later
// SPDX-FileCopyrightText: Copyright softdev
// SPDX-FileContributor: Modified by Tantric and rodries

use alloc::string::String;
use core::fmt;
use core::time::Duration;

use crate::session::{Position, Session};
use crate::{Access, Attributes, DiskSpace, Entry, Error, Network, OpenMode, Sharing, netbios};

#[doc(alias = "CONN_TIMEOUT")]
const TIME_LIMIT: Duration = Duration::from_secs(6);

const DIRECT_PORT: u16 = 445;
const NETBIOS_PORT: u16 = 139;

/// Share to use, and who wants to.
#[derive(Clone, PartialEq, Eq)]
pub struct Login {
    /// Name or address, up to 80 bytes.
    pub server: String,
    /// Up to 80 bytes.
    pub share: String,
    /// Up to 20 bytes. Servers may let in guests without a name.
    pub user: String,
    /// Up to 127 bytes.
    pub password: String,
}

impl Login {
    fn is_valid(&self) -> bool {
        self.server.len() <= 80
            && self.share.len() <= 80
            && self.user.len() <= 20
            && self.password.len() <= 127
    }
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login")
            .field("server", &self.server)
            .field("share", &self.share)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

/// Open file. It has to be given back to [`Client::close`].
#[doc(alias = "SMBFILE")]
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub struct File {
    id: u16,
    /// The connection that `id` belongs to.
    connection: u32,
}

/// Connection to a share.
///
/// Paths start at the top of the share. Both kinds of slashes separate names.
///
/// When the connection was lost, the next call that takes a path makes a new one.
/// Files that were open then give [`Error::StaleFile`]. Dropping the client ends the
/// connection.
#[doc(alias = "SMBCONN")]
#[doc(alias = "SMB_Close")]
#[derive(Debug)]
pub struct Client<N: Network> {
    network: N,
    login: Login,
    /// The port that has worked.
    port: Option<u16>,
    session: Option<Session<N::Stream>>,
    /// Counts the connections.
    connection: u32,
}

impl<N: Network> Client<N> {
    #[doc(alias = "SMB_Connect")]
    pub fn new(network: N, login: Login) -> Result<Self, Error> {
        if !login.is_valid() {
            return Err(Error::InvalidLogin);
        }
        let mut client = Self {
            network,
            login,
            port: None,
            session: None,
            connection: 0,
        };
        client.connect()?;
        Ok(client)
    }

    #[doc(alias = "do_netconnect")]
    fn connect_to(&mut self, port: u16) -> Result<(), Error> {
        let mut stream = self.network.connect(&self.login.server, port, TIME_LIMIT)?;
        if port == NETBIOS_PORT {
            netbios::request_session(&mut stream)?;
        }
        self.session = Some(Session::new(stream, &self.login)?);
        self.connection = self.connection.wrapping_add(1);
        self.port = Some(port);
        Ok(())
    }

    fn connect(&mut self) -> Result<(), Error> {
        if let Some(port) = self.port {
            return self.connect_to(port);
        }
        match self.connect_to(DIRECT_PORT) {
            // Both ports lead to the same users. A second failure may lock one out.
            result @ (Ok(()) | Err(Error::Refused(_))) => result,
            Err(Error::Network) => self.connect_to(NETBIOS_PORT),
            Err(error) => self.connect_to(NETBIOS_PORT).map_err(|_| error),
        }
    }

    /// Runs commands on the connection, which must exist.
    fn run<T>(
        &mut self,
        action: impl FnOnce(&mut Session<N::Stream>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let result = action(self.session.as_mut().ok_or(Error::Network)?);
        if result.as_ref().is_err_and(|error| error.ends_connection()) {
            self.session = None;
        }
        result
    }

    fn run_on_file<T>(
        &mut self,
        file: &File,
        action: impl FnOnce(&mut Session<N::Stream>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if self.session.is_none() || file.connection != self.connection {
            return Err(Error::StaleFile);
        }
        self.run(action)
    }

    /// Makes sure that the server still answers, and connects again if not.
    #[doc(alias = "SMB_Reconnect")]
    pub fn ensure_connected(&mut self) -> Result<(), Error> {
        match self.run(|session| session.path_information("\\")) {
            // Any answer will do.
            Ok(_) | Err(Error::Refused(_)) => Ok(()),
            Err(_) => self.connect(),
        }
    }

    /// Runs commands that must not be repeated, so the connection is tested first.
    fn run_once<T>(
        &mut self,
        action: impl FnOnce(&mut Session<N::Stream>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.ensure_connected()?;
        self.run(action)
    }

    #[doc(alias = "SMB_PathInfo")]
    pub fn entry(&mut self, path: &str) -> Result<Entry, Error> {
        let path = absolute(path)?;
        if self.session.is_none() {
            self.connect()?;
        }
        self.run(|session| session.path_information(&path))
    }

    /// Searches a directory. The last part of the pattern may contain `*` and `?`.
    ///
    /// Hidden files, system files and directories are only found with their
    /// attribute.
    #[doc(alias = "SMB_FindFirst")]
    pub fn search(
        &mut self,
        pattern: &str,
        attributes: Attributes,
    ) -> Result<Search<'_, N>, Error> {
        let pattern = absolute(pattern)?;
        let (position, first) =
            match self.run_once(|session| session.find_first(&pattern, attributes)) {
                Ok((position, first)) => (Some(position), first),
                Err(Error::Refused(status)) if status.is_end_of_search() => (None, None),
                Err(error) => return Err(error),
            };
        Ok(Search {
            client: self,
            position: position.filter(|position| !position.is_done),
            first,
        })
    }

    #[doc(alias = "SMB_OpenFile")]
    pub fn open(
        &mut self,
        path: &str,
        access: Access,
        sharing: Sharing,
        mode: OpenMode,
    ) -> Result<File, Error> {
        let path = absolute(path)?;
        let id = self.run_once(|session| session.open(&path, access, sharing, mode))?;
        Ok(File {
            id,
            connection: self.connection,
        })
    }

    #[doc(alias = "SMB_CloseFile")]
    pub fn close(&mut self, file: File) -> Result<(), Error> {
        self.run_on_file(&file, |session| session.close(file.id))
    }

    /// Fills the buffer from a position in the file. Returns the number of bytes,
    /// which is only smaller at the end of the file.
    #[doc(alias = "SMB_ReadFile")]
    pub fn read(&mut self, file: &File, offset: u64, buffer: &mut [u8]) -> Result<usize, Error> {
        let mut done = 0;
        while done < buffer.len() {
            let part = &mut buffer[done..];
            let at = offset + done as u64;
            match self.run_on_file(file, |session| session.read(file.id, at, part)) {
                Ok(0) => break,
                Ok(len) => done += len,
                Err(Error::Refused(status)) if status.is_end_of_file() => break,
                Err(error) => return Err(error),
            }
        }
        Ok(done)
    }

    /// Writes to a position in the file. Returns the number of bytes, which is
    /// only smaller when the server takes no more.
    #[doc(alias = "SMB_WriteFile")]
    pub fn write(&mut self, file: &File, offset: u64, data: &[u8]) -> Result<usize, Error> {
        let mut done = 0;
        while done < data.len() {
            let at = offset + done as u64;
            match self.run_on_file(file, |session| session.write(file.id, at, &data[done..]))? {
                0 => break,
                len => done += len,
            }
        }
        Ok(done)
    }

    #[doc(alias = "SMB_CreateDirectory")]
    pub fn create_directory(&mut self, path: &str) -> Result<(), Error> {
        let path = absolute(path)?;
        self.run_once(|session| session.create_directory(&path))
    }

    /// Deletes an empty directory.
    #[doc(alias = "SMB_DeleteDirectory")]
    pub fn delete_directory(&mut self, path: &str) -> Result<(), Error> {
        let path = absolute(path)?;
        self.run_once(|session| session.delete_directory(&path))
    }

    #[doc(alias = "SMB_DeleteFile")]
    pub fn delete(&mut self, path: &str) -> Result<(), Error> {
        let path = absolute(path)?;
        self.run_once(|session| session.delete(&path))
    }

    #[doc(alias = "SMB_Rename")]
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        let (from, to) = (absolute(from)?, absolute(to)?);
        self.run_once(|session| session.rename(&from, &to))
    }

    #[doc(alias = "SMB_DiskInformation")]
    pub fn disk_space(&mut self) -> Result<DiskSpace, Error> {
        self.run_once(Session::disk_space)
    }
}

/// Path from the top of the share.
fn absolute(path: &str) -> Result<String, Error> {
    #[doc(alias = "SMB_MAXPATH")]
    const MAX_LEN: usize = 4096;
    if path.len() >= MAX_LEN || path.contains('\0') {
        return Err(Error::InvalidPath);
    }
    let mut absolute = path.replace('/', "\\");
    if !absolute.starts_with('\\') {
        absolute.insert(0, '\\');
    }
    Ok(absolute)
}

/// Entries that match a pattern. The search ends when this is dropped.
#[doc(alias = "SMB_FindClose")]
pub struct Search<'a, N: Network> {
    client: &'a mut Client<N>,
    /// Where the server continues, if it has more.
    position: Option<Position>,
    first: Option<Entry>,
}

impl<N: Network> Iterator for Search<'_, N> {
    type Item = Result<Entry, Error>;

    #[doc(alias = "SMB_FindNext")]
    fn next(&mut self) -> Option<Self::Item> {
        if let Some(first) = self.first.take() {
            return Some(Ok(first));
        }
        let mut position = self.position.take()?;
        let result = self.client.run(|session| session.find_next(&mut position));
        match result {
            Err(Error::Refused(status)) if status.is_end_of_search() => None,
            Ok(entry) => {
                self.position = Some(position).filter(|position| !position.is_done);
                entry.map(Ok)
            }
            Err(error) => Some(Err(error)),
        }
    }
}

impl<N: Network> Drop for Search<'_, N> {
    fn drop(&mut self) {
        if let Some(position) = self.position {
            // The server forgets the search with the connection at the latest.
            let _ = self.client.run(|session| session.close_search(position));
        }
    }
}
